// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <QtCore/QObject>
#include <QtCore/QPoint>

class QWheelEvent;

// Makes a page follow two fingers on a touchpad as it does in GNOME's own apps.
//
// - A Flickable moves by the bare distance Wayland gives, where GTK takes it
//   2.5 times: the same swipe went less than half as far here.
// - A Flickable stands still for the first three steps of a swipe, about
//   40 ms, and what the fingers did in them is lost. Two tiny steps go ahead
//   of the first, so that it already moves for that one.
//
// Wheel notches stay as they are, and so do handlers that read a wheel's angle.
//
// Installed on the application, it does this for every window and view.
class TouchpadScroll : public QObject
{
public:
    static constexpr double Reach = 2.5;

    using QObject::QObject;

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    bool send(QObject *window, const QWheelEvent &like, QPoint pixels, QPoint angle, quint64 time);

    // What was too little for a whole pixel, for the next event.
    QPointF rest_;
    bool begins_ = false;
    bool sending_ = false;
};
