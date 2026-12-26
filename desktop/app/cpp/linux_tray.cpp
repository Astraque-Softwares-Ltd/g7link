// SPDX-License-Identifier: GPL-3.0-or-later
// The tray icon and its menu.
#include "app_helpers.h"
#include "qt_main_thread.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QPointer>
#include <QtCore/QString>
#include <QtGui/QAction>
#include <QtGui/QIcon>
#include <QtWidgets/QApplication>
#include <QtWidgets/QMenu>
#include <QtWidgets/QSystemTrayIcon>

#include <chrono>
#include <condition_variable>
#include <deque>
#include <mutex>
#include <string>
#include <utility>

namespace {
struct LinuxTrayState {
    QPointer<QSystemTrayIcon> icon;
    QPointer<QMenu> menu;
    QPointer<QAction> takePhotoAction;
    QPointer<QAction> scanDocumentAction;
    QPointer<QAction> findPhoneAction;
    QPointer<QAction> openLinkAction;
    QPointer<QAction> pauseAction;
    bool phoneActionsEnabled = false;
    std::mutex mutex;
    std::condition_variable cv;
    std::deque<std::string> actions;
};

LinuxTrayState &linuxTray()
{
    static LinuxTrayState *state = new LinuxTrayState();
    return *state;
}

void pushTrayAction(const char *action)
{
    auto &st = linuxTray();
    {
        std::lock_guard<std::mutex> lock(st.mutex);
        st.actions.emplace_back(action);
    }
    st.cv.notify_all();
}
} // namespace

void linux_tray_setup(
    rust::Str icon_path,
    rust::Str tooltip,
    rust::Str open_label,
    rust::Str command_palette_label,
    rust::Str shelf_label,
    rust::Str record_screen_label,
    rust::Str take_photo_label,
    rust::Str scan_document_label,
    rust::Str find_phone_label,
    rust::Str open_link_label,
    rust::Str pause_notifications_label,
    rust::Str quit_label)
{
    const QString iconPath = QString::fromUtf8(icon_path.data(), static_cast<qsizetype>(icon_path.size()));
    const QString tooltipStr = QString::fromUtf8(tooltip.data(), static_cast<qsizetype>(tooltip.size()));
    const QString openStr = QString::fromUtf8(open_label.data(), static_cast<qsizetype>(open_label.size()));
    const QString paletteStr = QString::fromUtf8(command_palette_label.data(), static_cast<qsizetype>(command_palette_label.size()));
    const QString shelfStr = QString::fromUtf8(shelf_label.data(), static_cast<qsizetype>(shelf_label.size()));
    const QString recordStr = QString::fromUtf8(record_screen_label.data(), static_cast<qsizetype>(record_screen_label.size()));
    const QString photoStr = QString::fromUtf8(take_photo_label.data(), static_cast<qsizetype>(take_photo_label.size()));
    const QString scanStr = QString::fromUtf8(scan_document_label.data(), static_cast<qsizetype>(scan_document_label.size()));
    const QString findPhoneStr = QString::fromUtf8(find_phone_label.data(), static_cast<qsizetype>(find_phone_label.size()));
    const QString openLinkStr = QString::fromUtf8(open_link_label.data(), static_cast<qsizetype>(open_link_label.size()));
    const QString pauseStr = QString::fromUtf8(pause_notifications_label.data(), static_cast<qsizetype>(pause_notifications_label.size()));
    const QString quitStr = QString::fromUtf8(quit_label.data(), static_cast<qsizetype>(quit_label.size()));

    {
        // Here and not in the queued part below, which could run after linux_tray_teardown and take the
        // "__stop" that ends the caller's wait. The caller only starts waiting once this returns.
        auto &st = linuxTray();
        std::lock_guard<std::mutex> lock(st.mutex);
        st.actions.clear();
    }

    runOnQtMainThread([=]() {
        if (!qobject_cast<QApplication *>(QCoreApplication::instance()))
            return;
        auto &st = linuxTray();
        if (st.icon) {
            st.icon->hide();
            delete st.icon.data();
        }
        if (st.menu) {
            delete st.menu.data();
        }

        // Menu order matches src/linux/tray.rs:
        // Take Photo, Scan Document, Separator, Open, Command Palette, Shelf, Record Screen, Find Phone, Open Link, Separator, Quit.
        const bool enabled = st.phoneActionsEnabled;
        auto *menu = new QMenu();
        QAction *takePhoto = menu->addAction(photoStr);
        takePhoto->setEnabled(enabled);
        QObject::connect(takePhoto, &QAction::triggered, menu, []() { pushTrayAction("TAKE_PHOTO"); });

        QAction *scanDoc = menu->addAction(scanStr);
        scanDoc->setEnabled(enabled);
        QObject::connect(scanDoc, &QAction::triggered, menu, []() { pushTrayAction("SCAN_DOCUMENT"); });

        menu->addSeparator();
        QObject::connect(menu->addAction(openStr), &QAction::triggered, menu, []() { pushTrayAction("OPEN"); });
        QObject::connect(menu->addAction(paletteStr), &QAction::triggered, menu, []() { pushTrayAction("COMMAND_PALETTE"); });
        QObject::connect(menu->addAction(shelfStr), &QAction::triggered, menu, []() { pushTrayAction("SHELF"); });
        QObject::connect(menu->addAction(recordStr), &QAction::triggered, menu, []() { pushTrayAction("RECORD_SCREEN"); });

        QAction *findPhone = menu->addAction(findPhoneStr);
        findPhone->setEnabled(enabled);
        QObject::connect(findPhone, &QAction::triggered, menu, []() { pushTrayAction("FIND_PHONE"); });

        QAction *openLink = menu->addAction(openLinkStr);
        openLink->setEnabled(enabled);
        QObject::connect(openLink, &QAction::triggered, menu, []() { pushTrayAction("OPEN_LINK"); });

        QAction *pause = menu->addAction(pauseStr);
        QObject::connect(pause, &QAction::triggered, menu, []() { pushTrayAction("PAUSE_NOTIFICATIONS"); });

        menu->addSeparator();
        QObject::connect(menu->addAction(quitStr), &QAction::triggered, menu, []() { pushTrayAction("QUIT"); });

        auto *tray = new QSystemTrayIcon(QCoreApplication::instance());
        QIcon icon = appIcon();
        if (icon.isNull() && !iconPath.isEmpty())
            icon = QIcon(iconPath);
        tray->setIcon(icon);
        tray->setToolTip(tooltipStr);
        tray->setContextMenu(menu);
        QObject::connect(tray, &QSystemTrayIcon::activated, tray, [](QSystemTrayIcon::ActivationReason reason) {
            if (reason == QSystemTrayIcon::Trigger || reason == QSystemTrayIcon::DoubleClick)
                pushTrayAction("OPEN");
        });
        tray->show();

        st.icon = tray;
        st.menu = menu;
        st.takePhotoAction = takePhoto;
        st.scanDocumentAction = scanDoc;
        st.findPhoneAction = findPhone;
        st.openLinkAction = openLink;
        st.pauseAction = pause;
    });
}

void linux_tray_set_pause_label(rust::Str label)
{
    const QString text = QString::fromUtf8(label.data(), static_cast<qsizetype>(label.size()));
    runOnQtMainThread([text]() {
        if (auto *action = linuxTray().pauseAction.data())
            action->setText(text);
    });
}

void linux_tray_set_tooltip(rust::Str tooltip)
{
    const QString tooltipStr = QString::fromUtf8(tooltip.data(), static_cast<qsizetype>(tooltip.size()));
    runOnQtMainThread([tooltipStr]() {
        if (auto *icon = linuxTray().icon.data())
            icon->setToolTip(tooltipStr);
    });
}

void linux_tray_set_find_phone_enabled(bool enabled)
{
    runOnQtMainThread([enabled]() {
        auto &st = linuxTray();
        st.phoneActionsEnabled = enabled;
        if (auto *act = st.takePhotoAction.data())
            act->setEnabled(enabled);
        if (auto *act = st.scanDocumentAction.data())
            act->setEnabled(enabled);
        if (auto *act = st.findPhoneAction.data())
            act->setEnabled(enabled);
        if (auto *act = st.openLinkAction.data())
            act->setEnabled(enabled);
    });
}

void linux_tray_teardown()
{
    // Queued like a menu choice: linux_tray_wait_action waits without a timeout, and a bare notify
    // is lost when it comes just before the wait. The caller has set its stop flag by now.
    pushTrayAction("__stop");
    runOnQtMainThread([]() {
        auto &s = linuxTray();
        if (s.icon) {
            s.icon->hide();
            delete s.icon.data();
        }
        if (s.menu) {
            delete s.menu.data();
        }
        s.takePhotoAction = nullptr;
        s.scanDocumentAction = nullptr;
        s.findPhoneAction = nullptr;
        s.openLinkAction = nullptr;
    });
}

rust::String linux_tray_wait_action(uint32_t timeout_ms)
{
    auto &st = linuxTray();
    std::unique_lock<std::mutex> lock(st.mutex);
    if (st.actions.empty() && timeout_ms > 0) {
        st.cv.wait_for(lock, std::chrono::milliseconds(timeout_ms));
    }
    if (!st.actions.empty()) {
        std::string next = std::move(st.actions.front());
        st.actions.pop_front();
        return rust::String(next);
    }
    return rust::String();
}
