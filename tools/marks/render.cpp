// SPDX-License-Identifier: GPL-3.0-or-later
// Reads a mark through Qt's image plugins, the way the desktop app does at runtime.
//
//   render --size <file>                               prints "<width> <height>"
//   render --render <file> <out> <box> [<background>]  writes <out> (.png or .webp)
//
// --render fits the file in a <box> x <box> square keeping its aspect, drawn as vectors for an
// SVG. With <background> (any colour QColor reads, such as #18181B) the raster is opaque over
// that colour; without it, transparent. A .webp is written lossless.
#include <QtCore/QFileInfo>
#include <QtCore/QStringList>
#include <QtGui/QColor>
#include <QtGui/QGuiApplication>
#include <QtGui/QImage>
#include <QtGui/QImageReader>
#include <QtGui/QImageWriter>
#include <QtGui/QPainter>

#include <cmath>
#include <cstdio>

namespace {

constexpr int MAX_BOX = 4096;

int fail(const QString &message)
{
    std::fprintf(stderr, "render: %s\n", qPrintable(message));
    return 1;
}

int usage()
{
    std::fprintf(stderr, "usage: render --size <file>\n"
                         "       render --render <file> <out> <box> [<background>]\n");
    return 2;
}

QSize fitted(QSize intrinsic, int box)
{
    if (intrinsic.width() >= intrinsic.height()) {
        const int h = int(std::lround(double(box) * intrinsic.height() / intrinsic.width()));
        return {box, qMax(1, h)};
    }
    const int w = int(std::lround(double(box) * intrinsic.width() / intrinsic.height()));
    return {qMax(1, w), box};
}

int size(const QString &file)
{
    QImageReader reader(file);
    const QSize s = reader.size();
    if (!s.isValid() || s.isEmpty())
        return fail(QStringLiteral("%1: no size (%2)").arg(file, reader.errorString()));
    std::printf("%d %d\n", s.width(), s.height());
    return 0;
}

int render(const QString &file, const QString &out, const QString &boxText, const QString &background)
{
    bool ok = false;
    const int box = boxText.toInt(&ok);
    if (!ok || box < 1 || box > MAX_BOX)
        return fail(QStringLiteral("box must be 1 to %1, not %2").arg(MAX_BOX).arg(boxText));
    QColor ground;
    if (!background.isEmpty()) {
        ground = QColor::fromString(background);
        if (!ground.isValid())
            return fail(QStringLiteral("not a colour: %1").arg(background));
    }

    QImageReader reader(file);
    const QSize intrinsic = reader.size();
    if (!intrinsic.isValid() || intrinsic.isEmpty())
        return fail(QStringLiteral("%1: no size (%2)").arg(file, reader.errorString()));
    const QSize target = fitted(intrinsic, box);
    reader.setScaledSize(target);
    QImage mark = reader.read();
    if (mark.isNull())
        return fail(QStringLiteral("%1: %2").arg(file, reader.errorString()));
    mark = mark.convertToFormat(QImage::Format_ARGB32);

    QImage result = mark;
    if (ground.isValid()) {
        result = QImage(mark.size(), QImage::Format_ARGB32);
        result.fill(ground);
        QPainter painter(&result);
        painter.drawImage(0, 0, mark);
    }

    const QString suffix = QFileInfo(out).suffix().toLower();
    if (suffix != QLatin1String("png") && suffix != QLatin1String("webp"))
        return fail(QStringLiteral("%1: write a .png or a .webp").arg(out));
    QImageWriter writer(out, suffix.toLatin1());
    if (suffix == QLatin1String("webp"))
        writer.setQuality(100);
    if (!writer.write(result))
        return fail(QStringLiteral("%1: %2").arg(out, writer.errorString()));
    return 0;
}

} // namespace

int main(int argc, char **argv)
{
    QGuiApplication app(argc, argv);
    const QStringList args = app.arguments().mid(1);
    if (args.size() == 2 && args[0] == QLatin1String("--size"))
        return size(args[1]);
    if ((args.size() == 4 || args.size() == 5) && args[0] == QLatin1String("--render"))
        return render(args[1], args[2], args[3], args.size() == 5 ? args[4] : QString());
    return usage();
}
