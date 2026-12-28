// SPDX-License-Identifier: GPL-3.0-or-later
#include "app_helpers.h"
#include "qt_main_thread.h"
#include "touchpad_scroll.h"
#include "video_view.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QDateTime>
#include <QtCore/QDir>
#include <QtCore/QFileInfo>
#include <QtCore/QLibraryInfo>
#include <QtCore/QLocale>
#include <QtCore/QMimeData>
#include <QtCore/QPointer>
#include <QtCore/QStringList>
#include <QtCore/QTranslator>
#include <QtCore/QUrl>
#include <QtCore/QtEnvironmentVariables>
#include <QtGui/QDrag>
#include <QtGui/QFontDatabase>
#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>
#include <QtGui/QImage>
#include <QtGui/QImageReader>
#include <QtGui/QPixmap>
#include <QtGui/QPixmapCache>
#include <QtQml/QQmlApplicationEngine>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickWindow>

#include <QtCore/QBuffer>
#include <QtCore/QMetaObject>
#include <QtCore/QTimer>
#include <QtGui/QClipboard>
#include <QtGui/QScreen>
#include <QtWidgets/QApplication>
#include <algorithm>
#include <chrono>
#include <fstream>
#include <string>
#include <vector>

QIcon &appIcon()
{
    static QIcon icon;
    return icon;
}

namespace {
QPointer<QQmlEngine> &qmlEngineRef()
{
    static QPointer<QQmlEngine> engine;
    return engine;
}

// Every QML engine registered, for retranslating them all when the
// language changes (gone ones drop out on their own).
QList<QPointer<QQmlEngine>> &allEngines()
{
    static QList<QPointer<QQmlEngine>> engines;
    return engines;
}

void remember(QQmlEngine *engine)
{
    auto &engines = allEngines();
    engines.removeIf([](const QPointer<QQmlEngine> &e) { return e.isNull(); });
    if (!engines.contains(engine))
        engines.append(engine);
}
} // namespace

void register_qml_engine(QQmlEngine *engine)
{
    if (engine) {
        qmlEngineRef() = engine;
        remember(engine);
    }
}

void register_qml_app_engine(QQmlApplicationEngine &engine)
{
    qmlEngineRef() = &engine;
    remember(&engine);
}

#include <QtCore/QDateTime>
#include <QtCore/QFile>
#include <QtCore/QTextStream>

#include <atomic>
#include <cstdio>

namespace {
std::atomic<int> &qmlProblems()
{
    static std::atomic<int> count { 0 };
    return count;
}

// A warning or error from QML: a component that didn't load, a binding or
// a script that failed. Also NativeWindow's, which CI should fail on too.
bool isQmlProblem(QtMsgType type, const QMessageLogContext &ctx, const QString &msg)
{
    if (type != QtWarningMsg && type != QtCriticalMsg && type != QtFatalMsg)
        return false;
    return (ctx.file && QByteArray(ctx.file).startsWith("qrc:/")) || msg.contains(QStringLiteral("qrc:/"))
        || msg.startsWith(QStringLiteral("NativeWindow:"));
}

// `--ui-check`: messages go to stderr, not the log file, and QML problems
// are counted.
void uiCheckMessageHandler(QtMsgType type, const QMessageLogContext &ctx, const QString &msg)
{
    if (type == QtDebugMsg)
        return;
    if (isQmlProblem(type, ctx, msg))
        qmlProblems().fetch_add(1);
    std::fprintf(stderr, "[%d] %s (%s:%d)\n", int(type), qUtf8Printable(msg), ctx.file ? ctx.file : "", ctx.line);
    std::fflush(stderr);
}

// The app's logs folder (`<data>/logs`), so a test instance with its own
// data folder doesn't write into the installed app's.
QString &qmlLogDir()
{
    static QString dir;
    return dir;
}

void qtLogMessageHandler(QtMsgType type, const QMessageLogContext &ctx, const QString &msg)
{
    if (type == QtDebugMsg)
        return;
    const QString &dirPath = qmlLogDir();
    if (dirPath.isEmpty())
        return;
    QDir().mkpath(dirPath);
    QFile file(dirPath + QStringLiteral("/qml.log"));
    if (file.open(QIODevice::WriteOnly | QIODevice::Append | QIODevice::Text)) {
        QTextStream ts(&file);
        ts << QDateTime::currentDateTimeUtc().toString(Qt::ISODate) << " [" << type << "] "
           << msg << " (" << (ctx.file ? ctx.file : "") << ":" << ctx.line << ")\n";
    }
}
void prepareQtCommon()
{
    // Windows get an alpha channel, so the ones drawn with transparent
    // corners (the island, the shelf) show what's behind them.
    QQuickWindow::setDefaultAlphaBuffer(true);
    qputenv("QSG_RENDER_LOOP", "basic");
    // Qt's V4 JS engine reserves 2 x QV4_JS_MAX_STACK_SIZE of committed RW
    // memory (8 MB by default). 512 KB per stack (1 MB total) is plenty for
    // UI bindings and saves 7 MB of private commit in the tray.
    qputenv("QV4_JS_MAX_STACK_SIZE", "524288");
}
} // namespace

void prepare_qt(rust::Str log_dir)
{
    qmlLogDir() = QString::fromUtf8(log_dir.data(), static_cast<qsizetype>(log_dir.size()));
    qInstallMessageHandler(qtLogMessageHandler);
    prepareQtCommon();
}

void set_ui_scale(int32_t percent)
{
    if (percent > 100 && percent <= 200 && !qEnvironmentVariableIsSet("QT_SCALE_FACTOR"))
        qputenv("QT_SCALE_FACTOR", QByteArray::number(percent / 100.0));
}

void prepare_qt_for_ui_check()
{
    qInstallMessageHandler(uiCheckMessageHandler);
    prepareQtCommon();
}

int32_t qml_problem_count()
{
    return qmlProblems().load();
}

void add_app_icon_image(int32_t size, rust::Slice<const uint8_t> rgba)
{
    if (size <= 0 || rgba.size() != static_cast<size_t>(size) * size * 4)
        return;
    // Copy: the image must not reference Rust memory after this call.
    const QImage image =
        QImage(rgba.data(), size, size, size * 4, QImage::Format_RGBA8888).copy();
    appIcon().addPixmap(QPixmap::fromImage(image));
}

void apply_app_icon()
{
    QGuiApplication::setWindowIcon(appIcon());
}

void keep_running_without_windows()
{
    QGuiApplication::setQuitOnLastWindowClosed(false);
}

int32_t load_bundled_fonts()
{
    int32_t loaded = 0;
    const QDir dir(QStringLiteral(":/fonts"));
    for (const QString &name : dir.entryList({QStringLiteral("*.ttf")}, QDir::Files)) {
        if (QFontDatabase::addApplicationFont(dir.filePath(name)) >= 0)
            ++loaded;
    }
    return loaded;
}

void trim_memory_caches()
{
    clear_idle_video_frames();
    QPixmapCache::clear();
    if (QQmlEngine *engine = qmlEngineRef().data()) {
        engine->collectGarbage();
        engine->trimComponentCache();
        engine->collectGarbage();
    }
}

bool start_external_drag(rust::Str file_path, rust::Str text_fallback)
{
    const QString path = QString::fromUtf8(file_path.data(), static_cast<qsizetype>(file_path.size())).trimmed();
    const QString text = QString::fromUtf8(text_fallback.data(), static_cast<qsizetype>(text_fallback.size()));
    if (path.isEmpty() && text.isEmpty())
        return false;

    auto *mime = new QMimeData();
    QPixmap dragPixmap;
    if (!path.isEmpty() && QFileInfo::exists(path)) {
        mime->setUrls({QUrl::fromLocalFile(path)});
        QImage img(path);
        if (!img.isNull()) {
            mime->setImageData(img);
            dragPixmap = QPixmap::fromImage(img.scaled(96, 96, Qt::KeepAspectRatio, Qt::SmoothTransformation));
        }
    } else if (!text.isEmpty()) {
        mime->setText(text);
    } else {
        delete mime;
        return false;
    }

    QDrag drag(QGuiApplication::instance());
    drag.setMimeData(mime);
    if (!dragPixmap.isNull())
        drag.setPixmap(dragPixmap);
    return drag.exec(Qt::CopyAction) != Qt::IgnoreAction;
}

namespace {
// The translators installed now, replaced when the language changes.
QPointer<QTranslator> &qtTranslator()
{
    static QPointer<QTranslator> t;
    return t;
}
QPointer<QTranslator> &appTranslator()
{
    static QPointer<QTranslator> t;
    return t;
}

void drop(QPointer<QTranslator> &translator)
{
    if (translator) {
        QCoreApplication::removeTranslator(translator);
        delete translator.data();
    }
    translator = nullptr;
}
} // namespace

rust::Vec<rust::String> system_ui_languages()
{
    rust::Vec<rust::String> out;
    for (const QString &tag : QLocale::system().uiLanguages())
        out.push_back(rust::String(tag.toStdString()));
    return out;
}

bool install_translator(rust::Str dir, rust::Str language)
{
    const QString folder = QString::fromUtf8(dir.data(), static_cast<qsizetype>(dir.size()));
    const QString chosen = QString::fromUtf8(language.data(), static_cast<qsizetype>(language.size()));
    const QLocale locale = chosen.isEmpty() ? QLocale::system() : QLocale(chosen);
    QLocale::setDefault(locale);
    drop(qtTranslator());
    drop(appTranslator());

    // Qt's own strings: file dialogs, context menus, the standard buttons.
    // windeployqt stages a merged `qt_<locale>.qm` in `translations/` beside the
    // executable, while a build from source finds `qtbase_<locale>.qm` in Qt's
    // own folder, so try both names in both places.
    const QStringList qtDirs{
        folder + QStringLiteral("/translations"),
        QLibraryInfo::path(QLibraryInfo::TranslationsPath),
    };
    for (const QString &qtDir : qtDirs) {
        for (const char *name : {"qtbase", "qt"}) {
            auto *qt = new QTranslator(QCoreApplication::instance());
            if (qt->load(locale, QString::fromLatin1(name), QStringLiteral("_"), qtDir)) {
                QCoreApplication::installTranslator(qt);
                qtTranslator() = qt;
                break;
            }
            delete qt;
        }
        if (qtTranslator())
            break;
    }

    // G7 Link's own strings, staged beside the executable. A locale with no
    // translation (`g7link_es_ES.qm` missing), or English, stays English.
    bool installed = false;
    auto *app = new QTranslator(QCoreApplication::instance());
    if (app->load(locale, QStringLiteral("g7link"), QStringLiteral("_"), folder)) {
        installed = QCoreApplication::installTranslator(app);
        appTranslator() = app;
    } else {
        delete app;
    }

    // Windows already open show the new language at once.
    for (const QPointer<QQmlEngine> &engine : allEngines()) {
        if (engine)
            engine->retranslate();
    }
    return installed;
}

rust::String translate(rust::Str context, rust::Str text)
{
    const std::string c(context.data(), context.size());
    const std::string t(text.data(), text.size());
    return rust::String(QCoreApplication::translate(c.c_str(), t.c_str()).toStdString());
}

// Bytes go into a std::vector in one copy: a rust::Vec grows a byte at a time
// through calls into Rust, half a second for a 12 MP photo's pixels.
std::unique_ptr<std::vector<uint8_t>> decode_image(rust::Slice<const uint8_t> bytes, uint32_t cover)
{
    auto result = std::make_unique<std::vector<uint8_t>>();
    if (bytes.empty())
        return result;
    QByteArray data = QByteArray::fromRawData(reinterpret_cast<const char *>(bytes.data()),
                                              static_cast<qsizetype>(bytes.size()));
    QBuffer buffer(&data);
    if (!buffer.open(QIODevice::ReadOnly))
        return result;
    QImageReader reader(&buffer);
    const int side = static_cast<int>(cover);
    const QSize size = reader.size();
    // A JPEG is scaled as it's read, so a photo's thumbnail never holds the whole photo.
    if (side > 0 && std::min(size.width(), size.height()) > side)
        reader.setScaledSize(size.scaled(side, side, Qt::KeepAspectRatioByExpanding));
    QImage img = reader.read();
    if (img.isNull())
        return result;
    // Moved in, it's converted in place where the two take the same room.
    const QImage argb = std::move(img).convertToFormat(QImage::Format_ARGB32);
    const uint32_t width = static_cast<uint32_t>(argb.width());
    const uint32_t height = static_cast<uint32_t>(argb.height());
    const size_t byteCount = static_cast<size_t>(argb.sizeInBytes());
    result->reserve(8 + byteCount);
    for (int i = 0; i < 4; ++i)
        result->push_back(static_cast<uint8_t>((width >> (i * 8)) & 0xFF));
    for (int i = 0; i < 4; ++i)
        result->push_back(static_cast<uint8_t>((height >> (i * 8)) & 0xFF));
    result->insert(result->end(), argb.constBits(), argb.constBits() + byteCount);
    return result;
}

bool app_window_active()
{
    return QGuiApplication::applicationState() == Qt::ApplicationActive;
}

std::unique_ptr<std::vector<uint8_t>> encode_png(rust::Slice<const uint8_t> bytes, bool fast,
                                                 std::vector<uint8_t> &pixels)
{
    // Quality 80 is zlib level 1: a 12 MP photo in half the time of level 4
    // (1.2 s against 2.4 to 3 s), 3 to 17% bigger. -1 is libpng's default, level 6.
    constexpr int FAST_QUALITY = 80;
    auto result = std::make_unique<std::vector<uint8_t>>();
    pixels.clear();
    if (bytes.empty())
        return result;
    QImage img;
    if (!img.loadFromData(bytes.data(), static_cast<int>(bytes.size())))
        return result;
    QByteArray png;
    QBuffer buffer(&png);
    if (!buffer.open(QIODevice::WriteOnly) || !img.save(&buffer, "PNG", fast ? FAST_QUALITY : -1))
        return result;
    // The PNG is lossless: reading it back gives these pixels, so they tell
    // the clipboard's watcher this copy from a new one without a second decode.
    const QImage argb = img.convertToFormat(QImage::Format_ARGB32);
    pixels.assign(argb.constBits(), argb.constBits() + argb.sizeInBytes());
    const auto *raw = reinterpret_cast<const uint8_t *>(png.constData());
    result->assign(raw, raw + png.size());
    return result;
}

rust::Vec<uint8_t> app_icon_png(rust::Str icon, uint32_t edge)
{
    // The largest edge a phone takes (remote::MAX_ICON_EDGE), and how long the
    // GUI thread may take to start drawing.
    constexpr uint32_t MAX_EDGE = 256;
    constexpr uint32_t DRAW_TIMEOUT_MS = 2000;
    rust::Vec<uint8_t> result;
    if (icon.empty() || edge == 0 || edge > MAX_EDGE)
        return result;
    // A QPixmap without a QGuiApplication ends the process.
    if (!qobject_cast<QGuiApplication *>(QCoreApplication::instance()))
        return result;
    const QString name = QString::fromUtf8(icon.data(), static_cast<qsizetype>(icon.size()));
    const int side = static_cast<int>(edge);
    QByteArray png;
    const bool drawn = runOnQtMainThreadSync(
        [&name, side, &png]() {
            QIcon qicon;
            if (QDir::isAbsolutePath(name)) {
                // Never a FIFO or a device, which would block the GUI thread.
                if (QFileInfo(name).isFile())
                    qicon = QIcon(name);
            } else {
                qicon = QIcon::fromTheme(name);
            }
            if (qicon.isNull())
                return;
            QImage image = qicon.pixmap(QSize(side, side), 1.0).toImage();
            if (image.isNull())
                return;
            if (image.width() > side || image.height() > side)
                image = image.scaled(side, side, Qt::KeepAspectRatio, Qt::SmoothTransformation);
            QBuffer buffer(&png);
            if (!buffer.open(QIODevice::WriteOnly) || !image.save(&buffer, "PNG"))
                png.clear();
        },
        DRAW_TIMEOUT_MS);
    if (!drawn)
        return result;
    result.reserve(static_cast<size_t>(png.size()));
    for (const char byte : png)
        result.push_back(static_cast<uint8_t>(byte));
    return result;
}

namespace {
// This process's arguments, as the kernel has them.
std::vector<std::string> processArguments()
{
    std::vector<std::string> args;
    std::ifstream cmdline("/proc/self/cmdline", std::ios::binary);
    std::string arg;
    while (std::getline(cmdline, arg, '\0'))
        args.push_back(arg);
    if (args.empty())
        args.emplace_back("g7link");
    return args;
}
} // namespace

std::unique_ptr<QGuiApplication> create_qt_app()
{
    // The real arguments: QML reads --minimized and --send-to from them. Qt
    // keeps pointers to them, so they live on.
    static std::vector<std::string> s_args = processArguments();
    static std::vector<char *> s_argv_list = [] {
        std::vector<char *> list;
        for (std::string &arg : s_args)
            list.push_back(arg.data());
        list.push_back(nullptr);
        return list;
    }();
    static int s_argc = static_cast<int>(s_args.size());
    auto app = std::unique_ptr<QGuiApplication>(new QApplication(s_argc, s_argv_list.data()));
    // On Wayland this is the app id, which is how the dock finds our icon and name.
    QGuiApplication::setDesktopFileName(QStringLiteral("g7link"));
    app->installEventFilter(new TouchpadScroll(app.get()));
    QObject::connect(app.get(), &QCoreApplication::aboutToQuit, app.get(), []() {
        qtEventLoopRunning().store(false, std::memory_order_release);
    });
    QMetaObject::invokeMethod(
        app.get(),
        []() {
            qtEventLoopRunning().store(true, std::memory_order_release);
        },
        Qt::QueuedConnection);
    if (QClipboard *cb = QGuiApplication::clipboard()) {
        QObject::connect(cb, &QClipboard::dataChanged, cb, []() {
            linux_clipboard_notify_external();
        });
    }
    return app;
}

bool linux_work_area(int32_t &x, int32_t &y, int32_t &w, int32_t &h)
{
    bool ok = false;
    int32_t rx = 0, ry = 0, rw = 0, rh = 0;
    if (runOnQtMainThreadSync([&]() {
            if (QScreen *screen = QGuiApplication::primaryScreen()) {
                const QRect avail = screen->availableGeometry();
                const qreal dpr = screen->devicePixelRatio() > 0.0 ? screen->devicePixelRatio() : 1.0;
                if (avail.width() > 0 && avail.height() > 0) {
                    rx = static_cast<int32_t>(avail.x() * dpr);
                    ry = static_cast<int32_t>(avail.y() * dpr);
                    rw = static_cast<int32_t>(avail.width() * dpr);
                    rh = static_cast<int32_t>(avail.height() * dpr);
                    ok = true;
                }
            }
        })
        && ok) {
        x = rx;
        y = ry;
        w = rw;
        h = rh;
        return true;
    }
    return false;
}

bool linux_screen_geometry(int32_t &x, int32_t &y, int32_t &w, int32_t &h)
{
    bool ok = false;
    int32_t rx = 0, ry = 0, rw = 0, rh = 0;
    if (runOnQtMainThreadSync([&]() {
            if (QScreen *screen = QGuiApplication::primaryScreen()) {
                const QRect geom = screen->geometry();
                const qreal dpr = screen->devicePixelRatio() > 0.0 ? screen->devicePixelRatio() : 1.0;
                if (geom.width() > 0 && geom.height() > 0) {
                    rx = static_cast<int32_t>(geom.x() * dpr);
                    ry = static_cast<int32_t>(geom.y() * dpr);
                    rw = static_cast<int32_t>(geom.width() * dpr);
                    rh = static_cast<int32_t>(geom.height() * dpr);
                    ok = true;
                }
            }
        })
        && ok) {
        x = rx;
        y = ry;
        w = rw;
        h = rh;
        return true;
    }
    return false;
}

void linux_set_activation_token(rust::Str token)
{
    if (token.empty())
        return;
    const QByteArray tok(token.data(), static_cast<qsizetype>(token.size()));
    runOnQtMainThread([tok]() {
        qputenv("XDG_ACTIVATION_TOKEN", tok);
        // The window shown or raised next takes it. If none does, it's dropped:
        // left set, it would hand the focus to whichever window opens later.
        QTimer::singleShot(std::chrono::seconds(5), qApp, [tok]() {
            if (qgetenv("XDG_ACTIVATION_TOKEN") == tok)
                qunsetenv("XDG_ACTIVATION_TOKEN");
        });
    });
}
