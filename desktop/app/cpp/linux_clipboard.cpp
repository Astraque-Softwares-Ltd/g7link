// SPDX-License-Identifier: GPL-3.0-or-later
// The clipboard: watched, read and written on Qt's main thread.
#include "app_helpers.h"
#include "qt_main_thread.h"

#include <QtCore/QBuffer>
#include <QtCore/QByteArray>
#include <QtCore/QFileInfo>
#include <QtCore/QList>
#include <QtCore/QMimeData>
#include <QtCore/QString>
#include <QtCore/QStringList>
#include <QtCore/QUrl>
#include <QtGui/QClipboard>
#include <QtGui/QGuiApplication>
#include <QtGui/QImage>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <mutex>
#include <string>
#include <vector>

namespace {
struct LinuxClipboardWatch {
    std::mutex mutex;
    std::condition_variable cv;
    std::atomic<uint64_t> seq { 1 };
};

LinuxClipboardWatch &linuxClipboardWatch()
{
    static LinuxClipboardWatch *watch = new LinuxClipboardWatch();
    return *watch;
}
} // namespace

uint64_t linux_clipboard_sequence()
{
    return linuxClipboardWatch().seq.load(std::memory_order_acquire);
}

uint64_t linux_clipboard_wait_change(uint64_t last_seq, uint32_t timeout_ms)
{
    auto &w = linuxClipboardWatch();
    uint64_t cur = w.seq.load(std::memory_order_acquire);
    if (cur != last_seq || timeout_ms == 0)
        return cur;
    std::unique_lock<std::mutex> lock(w.mutex);
    w.cv.wait_for(lock, std::chrono::milliseconds(timeout_ms), [&w, last_seq]() {
        return w.seq.load(std::memory_order_acquire) != last_seq;
    });
    return w.seq.load(std::memory_order_acquire);
}

void linux_clipboard_notify_external()
{
    auto &w = linuxClipboardWatch();
    {
        std::lock_guard<std::mutex> lock(w.mutex);
        w.seq.fetch_add(1, std::memory_order_release);
    }
    w.cv.notify_all();
}

bool linux_clipboard_read(
    bool check_privacy,
    bool &is_private,
    bool &has_files,
    rust::String &text,
    rust::String &html,
    rust::String &rtf,
    rust::Vec<uint8_t> &png_bytes)
{
    is_private = false;
    has_files = false;
    text = rust::String();
    html = rust::String();
    rtf = rust::String();
    png_bytes.clear();
    bool ran = false;
    bool priv = false;
    bool files = false;
    std::string outText;
    std::string outHtml;
    std::string outRtf;
    QByteArray outPng;

    if (!runOnQtMainThreadSync([&]() {
            QClipboard *cb = QGuiApplication::clipboard();
            if (!cb)
                return;
            ran = true;
            const QMimeData *mime = cb->mimeData(QClipboard::Clipboard);
            if (!mime)
                return;

            const QStringList formats = mime->formats();
            if (check_privacy) {
                for (const QString &fmt : formats) {
                    if (fmt.compare(QStringLiteral("x-gnome-privacy-hint"), Qt::CaseInsensitive) == 0
                        || fmt.compare(QStringLiteral("ExcludeClipboardContentFromMonitorProcessing"), Qt::CaseInsensitive) == 0
                        || fmt.compare(QStringLiteral("Clipboard Viewer Ignore"), Qt::CaseInsensitive) == 0) {
                        priv = true;
                        return;
                    }
                    if (fmt.compare(QStringLiteral("x-kde-passwordManagerHint"), Qt::CaseInsensitive) == 0) {
                        const QByteArray val = mime->data(fmt).trimmed();
                        if (val.isEmpty() || QString::fromUtf8(val).trimmed().compare(QStringLiteral("secret"), Qt::CaseInsensitive) == 0) {
                            priv = true;
                            return;
                        }
                    }
                }
            }

            if (mime->hasFormat(QStringLiteral("image/png"))) {
                outPng = mime->data(QStringLiteral("image/png"));
                if (!outPng.isEmpty())
                    return;
            }
            if (mime->hasImage()) {
                const QImage img = qvariant_cast<QImage>(mime->imageData());
                if (!img.isNull()) {
                    QBuffer buf(&outPng);
                    if (buf.open(QIODevice::WriteOnly) && img.save(&buf, "PNG")) {
                        return;
                    }
                    outPng.clear();
                }
            }

            for (const QString &fmt : formats) {
                if (fmt.compare(QStringLiteral("x-special/gnome-copied-files"), Qt::CaseInsensitive) == 0
                    || fmt.compare(QStringLiteral("x-special/mate-copied-files"), Qt::CaseInsensitive) == 0) {
                    files = true;
                    return;
                }
            }
            if (mime->hasUrls()) {
                for (const QUrl &u : mime->urls()) {
                    if (u.isLocalFile()) {
                        files = true;
                        return;
                    }
                }
            }

            if (mime->hasText()) {
                outText = mime->text().toStdString();
            }
            if (mime->hasHtml()) {
                outHtml = mime->html().toStdString();
            }
            if (mime->hasFormat(QStringLiteral("text/rtf"))) {
                const QByteArray r = mime->data(QStringLiteral("text/rtf"));
                outRtf.assign(r.constData(), static_cast<size_t>(r.size()));
            } else if (mime->hasFormat(QStringLiteral("application/rtf"))) {
                const QByteArray r = mime->data(QStringLiteral("application/rtf"));
                outRtf.assign(r.constData(), static_cast<size_t>(r.size()));
            }
        })) {
        return false;
    }
    if (!ran)
        return false;

    is_private = priv;
    has_files = files;
    text = rust::String(outText);
    html = rust::String(outHtml);
    rtf = rust::String(outRtf);
    if (!outPng.isEmpty()) {
        png_bytes.reserve(static_cast<size_t>(outPng.size()));
        const auto *raw = reinterpret_cast<const uint8_t *>(outPng.constData());
        for (qsizetype i = 0; i < outPng.size(); ++i)
            png_bytes.push_back(raw[i]);
    }
    return true;
}

rust::Vec<rust::String> linux_clipboard_read_files()
{
    rust::Vec<rust::String> result;
    std::vector<std::string> paths;
    if (runOnQtMainThreadSync([&]() {
            QClipboard *cb = QGuiApplication::clipboard();
            if (!cb)
                return;
            const QMimeData *mime = cb->mimeData(QClipboard::Clipboard);
            if (!mime)
                return;
            if (mime->hasUrls()) {
                for (const QUrl &u : mime->urls()) {
                    if (u.isLocalFile()) {
                        const QString local = u.toLocalFile();
                        if (!local.isEmpty() && QFileInfo::exists(local))
                            paths.push_back(local.toStdString());
                    }
                }
            }
            if (paths.empty()) {
                for (const char *fmt : { "x-special/gnome-copied-files", "x-special/mate-copied-files", "text/uri-list" }) {
                    const QString qfmt = QString::fromLatin1(fmt);
                    if (mime->hasFormat(qfmt)) {
                        const QString raw = QString::fromUtf8(mime->data(qfmt));
                        for (const QString &line : raw.split(QLatin1Char('\n'))) {
                            const QString trimmed = line.trimmed();
                            if (trimmed.startsWith(QStringLiteral("file://"))) {
                                const QUrl u(trimmed);
                                if (u.isLocalFile()) {
                                    const QString local = u.toLocalFile();
                                    if (!local.isEmpty() && QFileInfo::exists(local))
                                        paths.push_back(local.toStdString());
                                }
                            }
                        }
                        if (!paths.empty())
                            break;
                    }
                }
            }
        })) {
        for (const std::string &p : paths)
            result.push_back(rust::String(p));
    }
    return result;
}

bool linux_clipboard_write_text(rust::Str text, rust::Str html, rust::Str rtf, bool is_private)
{
    const QString qtext = QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size()));
    const QString qhtml = QString::fromUtf8(html.data(), static_cast<qsizetype>(html.size()));
    const QByteArray qrtf(rtf.data(), static_cast<qsizetype>(rtf.size()));
    bool ok = false;
    if (runOnQtMainThreadSync([&]() {
            QClipboard *cb = QGuiApplication::clipboard();
            if (!cb)
                return;
            auto *mime = new QMimeData();
            mime->setText(qtext);
            if (is_private) {
                mime->setData(QStringLiteral("x-kde-passwordManagerHint"), QByteArrayLiteral("secret"));
                mime->setData(QStringLiteral("x-gnome-privacy-hint"), QByteArrayLiteral("1"));
                mime->setData(QStringLiteral("ExcludeClipboardContentFromMonitorProcessing"), QByteArrayLiteral("1"));
                mime->setData(QStringLiteral("Clipboard Viewer Ignore"), QByteArrayLiteral("1"));
            } else {
                if (!qhtml.isEmpty())
                    mime->setHtml(qhtml);
                if (!qrtf.isEmpty()) {
                    mime->setData(QStringLiteral("text/rtf"), qrtf);
                    mime->setData(QStringLiteral("application/rtf"), qrtf);
                }
            }
            cb->setMimeData(mime, QClipboard::Clipboard);
            ok = true;
        })) {
        return ok;
    }
    return false;
}

bool linux_clipboard_write_image_png(rust::Slice<const uint8_t> png)
{
    if (png.empty())
        return false;
    const QByteArray bytes(reinterpret_cast<const char *>(png.data()), static_cast<qsizetype>(png.size()));
    bool ok = false;
    // The PNG alone, as the other ways onto the clipboard give it. With the
    // image set as well, the GUI thread would decode it here, and Qt would
    // encode it again on the GUI thread for each app that pastes it.
    if (runOnQtMainThreadSync([&]() {
            QClipboard *cb = QGuiApplication::clipboard();
            if (!cb)
                return;
            auto *mime = new QMimeData();
            mime->setData(QStringLiteral("image/png"), bytes);
            cb->setMimeData(mime, QClipboard::Clipboard);
            ok = true;
        })) {
        return ok;
    }
    return false;
}

bool linux_clipboard_write_files(rust::Slice<const rust::String> paths)
{
    if (paths.empty())
        return false;
    QList<QUrl> urls;
    QByteArray gnomePayload("copy");
    for (const rust::String &p : paths) {
        const QString qp = QString::fromUtf8(p.data(), static_cast<qsizetype>(p.size()));
        if (!qp.isEmpty()) {
            const QUrl u = QUrl::fromLocalFile(qp);
            urls.append(u);
            gnomePayload.append('\n');
            gnomePayload.append(u.toEncoded());
        }
    }
    if (urls.isEmpty())
        return false;
    bool ok = false;
    if (runOnQtMainThreadSync([&]() {
            QClipboard *cb = QGuiApplication::clipboard();
            if (!cb)
                return;
            auto *mime = new QMimeData();
            mime->setUrls(urls);
            mime->setData(QStringLiteral("x-special/gnome-copied-files"), gnomePayload);
            mime->setData(QStringLiteral("x-special/mate-copied-files"), gnomePayload);
            cb->setMimeData(mime, QClipboard::Clipboard);
            ok = true;
        })) {
        return ok;
    }
    return false;
}
