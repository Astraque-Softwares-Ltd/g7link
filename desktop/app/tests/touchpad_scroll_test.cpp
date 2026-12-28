// SPDX-License-Identifier: GPL-3.0-or-later
// How far a page goes under two fingers on a touchpad, and after they lift:
// TouchpadScroll and TouchpadGlide.qml with a real Flickable.
#include "touchpad_scroll.h"

#include <QtGui/QGuiApplication>
#include <QtGui/QPointingDevice>
#include <QtGui/QWheelEvent>
#include <QtQml/QQmlComponent>
#include <QtQuick/QQuickItem>
#include <QtQuick/QQuickView>
#include <QtTest/QtTest>

#include <cmath>
#include <memory>

namespace {
// The tiny steps ahead of a swipe may move it too, a pixel each, and half a
// pixel is rounded.
constexpr qreal AHEAD = 2.5;
} // namespace

class TouchpadScrollTest : public QObject
{
    Q_OBJECT

    QQuickView view_;
    QQuickItem *page_ = nullptr;
    std::unique_ptr<QPointingDevice> touchpad_ = std::make_unique<QPointingDevice>(
        QStringLiteral("touchpad"), 7, QInputDevice::DeviceType::TouchPad, QPointingDevice::PointerType::Finger,
        QInputDevice::Capability::Position | QInputDevice::Capability::Scroll | QInputDevice::Capability::PixelScroll,
        2, 0);
    qreal at() const { return page_->property("contentY").toReal(); }

    void fingers(int pixels, Qt::ScrollPhase phase)
    {
        const QPointF middle(100, 100);
        QWheelEvent event(middle, middle, QPoint(0, pixels), QPoint(0, pixels * 12), Qt::NoButton, Qt::NoModifier,
                          phase, false, Qt::MouseEventSynthesizedBySystem, touchpad_.get());
        event.setTimestamp(static_cast<quint64>(clock_.elapsed()) + 1000);
        QCoreApplication::sendEvent(&view_, &event);
    }
    // So many steps of so many pixels each, 10 ms apart. Returns how far the page went under them.
    qreal swipe(int step, int steps)
    {
        const qreal from = at();
        fingers(0, Qt::ScrollBegin);
        for (int n = 0; n < steps; ++n) {
            fingers(step, Qt::ScrollUpdate);
            QTest::qWait(10);
        }
        return at() - from;
    }
    QElapsedTimer clock_;

private slots:
    void initTestCase()
    {
        clock_.start();
        view_.setSource(QUrl::fromLocalFile(QStringLiteral(PAGE)));
        QVERIFY2(view_.status() == QQuickView::Ready, "the page didn't load");
        page_ = view_.rootObject();
        view_.show();
        QVERIFY(QTest::qWaitForWindowExposed(&view_));
    }
    void init()
    {
        QMetaObject::invokeMethod(page_, "cancelFlick");
        page_->setProperty("contentY", 1000.0);
    }

    void aSwipeGoesAsFarAsInOtherApps()
    {
        const qreal went = swipe(-4, 40);
        QVERIFY2(std::abs(went - 40 * 4 * TouchpadScroll::Reach) <= AHEAD, qPrintable(QString::number(went)));
        fingers(0, Qt::ScrollEnd);
    }
    void itMovesWithTheFirstStep()
    {
        for (const int step : {-3, 3}) {
            fingers(0, Qt::ScrollBegin);
            const qreal from = at();
            fingers(step, Qt::ScrollUpdate);
            QVERIFY2(std::abs(from - at() - step * TouchpadScroll::Reach) <= AHEAD, qPrintable(QString::number(at() - from)));
            fingers(0, Qt::ScrollEnd);
            QTest::qWait(5);
        }
    }
    void whatIsLessThanAPixelIsKept()
    {
        // 2.5 pixels each: neither 2 nor 3 of them.
        const qreal went = swipe(-1, 61);
        fingers(0, Qt::ScrollEnd);
        QVERIFY2(std::abs(went - 61 * TouchpadScroll::Reach) <= AHEAD, qPrintable(QString::number(went)));
    }
    void itGoesOnWhenTheFingersLift_data()
    {
        QTest::addColumn<int>("step");
        QTest::newRow("slowly") << -2;
        QTest::newRow("quickly") << -8;
    }
    void itGoesOnWhenTheFingersLift()
    {
        QFETCH(int, step);
        const qreal went = swipe(step, 30);
        const qreal speed = went / 0.3;
        const qreal lifted = at();
        fingers(0, Qt::ScrollEnd);
        QTest::qWait(900);
        const qreal glide = at() - lifted;
        // About 0.3 seconds' worth, however fast it was; a busy machine is slower.
        QVERIFY2(glide > speed * 0.12 && glide < speed * 0.42,
                 qPrintable(QStringLiteral("%1 px at %2 px/s").arg(glide).arg(speed)));
        QCOMPARE(page_->property("flickDeceleration").toReal(), flickDeceleration_);
    }
    void restingFingersDontMakeItGoOn()
    {
        swipe(-6, 20);
        QTest::qWait(200);
        const qreal lifted = at();
        fingers(0, Qt::ScrollEnd);
        QTest::qWait(300);
        QCOMPARE(at(), lifted);
    }
    void fingersStopItGoingOn()
    {
        swipe(-8, 30);
        fingers(0, Qt::ScrollEnd);
        QTest::qWait(50);
        swipe(4, 20);
        const qreal lifted = at();
        QTest::qWait(200);
        QVERIFY2(std::abs(at() - lifted) <= 1, "it went on under the fingers");
        fingers(0, Qt::ScrollEnd);
    }
    void aMousesNotchStaysAsItIs()
    {
        qreal went[2];
        for (const bool scaled : {false, true}) {
            init();
            scaled ? qApp->installEventFilter(filter_) : qApp->removeEventFilter(filter_);
            const QPointF middle(100, 100);
            QWheelEvent event(middle, middle, QPoint(), QPoint(0, -120), Qt::NoButton, Qt::NoModifier,
                              Qt::NoScrollPhase, false);
            event.setTimestamp(static_cast<quint64>(clock_.elapsed()) + 1000);
            QCoreApplication::sendEvent(&view_, &event);
            QTest::qWait(500);
            went[scaled] = at() - 1000;
        }
        QVERIFY(went[0] > 20);
        QVERIFY2(std::abs(went[0] - went[1]) <= 1, qPrintable(QString::number(went[1])));
    }

public:
    TouchpadScroll *filter_ = nullptr;
    qreal flickDeceleration_ = 1500;
};

int main(int argc, char **argv)
{
    QGuiApplication app(argc, argv);
    TouchpadScroll scroll;
    app.installEventFilter(&scroll);
    TouchpadScrollTest test;
    test.filter_ = &scroll;
    return QTest::qExec(&test, argc, argv);
}

#include "touchpad_scroll_test.moc"
