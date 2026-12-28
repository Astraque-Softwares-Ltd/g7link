// SPDX-License-Identifier: GPL-3.0-or-later
#include "panel_paint.h"

#include "g7link-desktop/src/bridge/panel.cxx.h"

#include <QColor>
#include <QFont>
#include <QFontMetricsF>
#include <QImage>
#include <QPainter>
#include <QPainterPath>
#include <QPen>

#include <cstddef>

namespace {

QString text_of(rust::Str text) { return QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size())); }

QFont font_of(rust::Str family, float size, int32_t weight) {
    QFont font(text_of(family));
    font.setPixelSize(qMax(1, qRound(size)));
    font.setWeight(static_cast<QFont::Weight>(qBound(1, weight, 1000)));
#if QT_VERSION >= QT_VERSION_CHECK(6, 7, 0)
    font.setVariableAxis("wght", static_cast<float>(weight));
    // All digits are as wide as each other.
    font.setFeature("tnum", 1);
#endif
    return font;
}

QPainterPath path_of(const PanelMark &mark) {
    QPainterPath path;
    std::size_t at = 0;
    for (const uint32_t count : mark.lines) {
        for (uint32_t point = 0; point < count && at + 1 < mark.points.size(); ++point, at += 2) {
            const QPointF to(mark.points[at], mark.points[at + 1]);
            point == 0 ? path.moveTo(to) : path.lineTo(to);
        }
    }
    path.setFillRule(Qt::OddEvenFill);
    return path;
}

} // namespace

rust::Vec<uint8_t> paint_panel(rust::Slice<const PanelMark> marks, int32_t width, int32_t height, float scale) {
    rust::Vec<uint8_t> pixels;
    QImage image(width, height, QImage::Format_ARGB32_Premultiplied);
    if (image.isNull())
        return pixels;
    image.fill(Qt::transparent);
    {
        QPainter painter(&image);
        painter.setRenderHints(QPainter::Antialiasing | QPainter::TextAntialiasing);
        painter.scale(scale, scale);
        for (const PanelMark &mark : marks) {
            const QRectF area(mark.x, mark.y, mark.width, mark.height);
            const QColor fill = QColor::fromRgba(mark.fill);
            painter.setBrush(fill.alpha() > 0 ? QBrush(fill) : QBrush(Qt::NoBrush));
            const QColor line = QColor::fromRgba(mark.line);
            const QPen pen(line, mark.line_width, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin);
            painter.setPen(line.alpha() > 0 ? pen : QPen(Qt::NoPen));
            if (!mark.text.empty()) {
                painter.setPen(fill);
                painter.setFont(font_of(mark.family, mark.size, mark.weight));
                painter.drawText(area, Qt::AlignCenter | Qt::TextSingleLine | Qt::TextDontClip, text_of(mark.text));
            } else if (!mark.lines.empty()) {
                painter.drawPath(path_of(mark));
            } else {
                painter.drawRoundedRect(area, mark.radius, mark.radius);
            }
        }
    }
    const auto row = static_cast<std::size_t>(width) * 4;
    pixels.reserve(row * static_cast<std::size_t>(height));
    for (int32_t y = 0; y < height; ++y) {
        const uchar *from = image.constScanLine(y);
        for (std::size_t x = 0; x < row; ++x)
            pixels.push_back(from[x]);
    }
    return pixels;
}

float panel_text_width(rust::Str text, rust::Str family, float size, int32_t weight) {
    return static_cast<float>(QFontMetricsF(font_of(family, size, weight)).horizontalAdvance(text_of(text)));
}
