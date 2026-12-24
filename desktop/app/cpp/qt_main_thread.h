// SPDX-License-Identifier: GPL-3.0-or-later
// Work done on Qt's main thread from any thread.
#pragma once

#include "qt_thread_sync.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QMetaObject>
#include <QtCore/QThread>

#include <atomic>
#include <cstdint>
#include <utility>

inline std::atomic<bool> &qtEventLoopRunning()
{
    static std::atomic<bool> running { false };
    return running;
}

template <typename F>
void runOnQtMainThread(F &&fn)
{
    QCoreApplication *app = QCoreApplication::instance();
    if (!app)
        return;
    if (QThread::currentThread() == app->thread()) {
        fn();
    } else {
        QMetaObject::invokeMethod(app, std::forward<F>(fn), Qt::QueuedConnection);
    }
}

template <typename F>
bool runOnQtMainThreadSync(F &&fn, uint32_t timeout_ms = 500)
{
    QCoreApplication *app = QCoreApplication::instance();
    if (!app)
        return false;
    if (QThread::currentThread() == app->thread()) {
        fn();
        return true;
    }
    if (!qtEventLoopRunning().load(std::memory_order_acquire))
        return false;
    return runOnThreadAndWait(app, std::forward<F>(fn), timeout_ms);
}
