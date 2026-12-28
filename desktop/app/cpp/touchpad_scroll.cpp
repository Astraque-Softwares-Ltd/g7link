// SPDX-License-Identifier: GPL-3.0-or-later
#include "touchpad_scroll.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QScopedValueRollback>
#include <QtGui/QWheelEvent>

namespace {
// The tiny steps that go ahead of a swipe. Qt Quick passes over a step without
// an angle, and a Flickable over a second one of the same time, so each has the
// smallest angle there is and a millisecond of its own before the first real one.
constexpr quint64 Ahead = 2;

int sign(int value)
{
    return (value > 0) - (value < 0);
}
} // namespace

bool TouchpadScroll::eventFilter(QObject *watched, QEvent *event)
{
    if (event->type() != QEvent::Wheel || sending_ || !watched->isWindowType())
        return false;
    auto *wheel = static_cast<QWheelEvent *>(event);
    const quint64 time = wheel->timestamp();
    if (wheel->phase() == Qt::ScrollBegin) {
        rest_ = QPointF();
        begins_ = true;
        // It comes at the same time as the first step.
        if (time > Ahead)
            wheel->setTimestamp(time - Ahead - 1);
        return false;
    }
    // Only fingers on a touchpad have phases and pixels on Wayland.
    if (wheel->phase() != Qt::ScrollUpdate || wheel->pixelDelta().isNull())
        return false;

    const QPointF far = QPointF(wheel->pixelDelta()) * Reach + rest_;
    const QPoint pixels = far.toPoint();
    rest_ = far - QPointF(pixels);
    if (begins_ && time > Ahead) {
        const QPoint tiny(sign(pixels.x()), sign(pixels.y()));
        for (quint64 before = Ahead; before > 0; --before)
            send(watched, *wheel, tiny, tiny, time - before);
    }
    begins_ = false;
    event->setAccepted(send(watched, *wheel, pixels, wheel->angleDelta(), time));
    return true;
}

bool TouchpadScroll::send(QObject *window, const QWheelEvent &like, QPoint pixels, QPoint angle, quint64 time)
{
    QWheelEvent step(like.position(), like.globalPosition(), pixels, angle, like.buttons(), like.modifiers(),
                     like.phase(), like.inverted(), like.source(), like.pointingDevice());
    step.setTimestamp(time);
    const QScopedValueRollback<bool> sending(sending_, true);
    QCoreApplication::sendEvent(window, &step);
    return step.isAccepted();
}
