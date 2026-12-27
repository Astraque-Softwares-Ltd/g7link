// SPDX-License-Identifier: GPL-3.0-or-later
// The tray icon and its menu.
#include "app_helpers.h"
#include "qt_main_thread.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QList>
#include <QtCore/QPointer>
#include <QtCore/QString>
#include <QtCore/QStringList>
#include <QtGui/QAction>
#include <QtGui/QActionGroup>
#include <QtGui/QIcon>
#include <QtGui/QPainter>
#include <QtGui/QPixmap>
#include <QtWidgets/QApplication>
#include <QtWidgets/QMenu>
#include <QtWidgets/QSystemTrayIcon>

#include <algorithm>
#include <chrono>
#include <condition_variable>
#include <deque>
#include <mutex>
#include <string>
#include <utility>

namespace {
struct LinuxTrayState {
    QPointer<QSystemTrayIcon> icon;
    QIcon plain;
    QPointer<QMenu> menu;
    QPointer<QAction> takePhotoAction;
    QPointer<QAction> scanDocumentAction;
    QPointer<QAction> findPhoneAction;
    QPointer<QAction> openLinkAction;
    QPointer<QAction> pauseAction;
    // The recorder's part, there while it records.
    QList<QPointer<QObject>> recording;
    QStringList recordingLabels;
    int recordingShown = -1;
    QString tooltip;
    QString recordingTip;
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

// The app's icon, with a red dot while something is recorded.
QIcon recordingIcon(const QIcon &icon)
{
    QIcon dotted;
    for (const int wanted : {16, 22, 24, 32, 48, 64}) {
        QPixmap pixmap = icon.pixmap(QSize(wanted, wanted), 1.0);
        // An icon without one this large gives a smaller one.
        const int side = std::min(pixmap.width(), pixmap.height());
        if (side <= 0)
            continue;
        QPainter painter(&pixmap);
        painter.setRenderHint(QPainter::Antialiasing);
        const qreal size = side * 0.5;
        // A clear rim, so that it stands apart from the icon on any panel.
        painter.setCompositionMode(QPainter::CompositionMode_Clear);
        painter.setBrush(Qt::black);
        painter.setPen(Qt::NoPen);
        const qreal rim = side / 16.0;
        painter.drawEllipse(QRectF(side - size - rim, side - size - rim, size + 2 * rim, size + 2 * rim));
        painter.setCompositionMode(QPainter::CompositionMode_SourceOver);
        painter.setBrush(QColor(0xe5, 0x39, 0x35));
        painter.drawEllipse(QRectF(side - size, side - size, size, size));
        painter.end();
        dotted.addPixmap(pixmap);
    }
    return dotted;
}

// Puts the recorder's entries on top of the menu, or takes them away.
void showRecording()
{
    auto &st = linuxTray();
    if (!st.menu)
        return;
    for (const auto &old : std::exchange(st.recording, {}))
        delete old.data();
    if (st.icon)
        st.icon->setIcon(st.recordingLabels.isEmpty() ? st.plain : recordingIcon(st.plain));
    if (st.recordingLabels.isEmpty())
        return;

    QMenu *menu = st.menu;
    QAction *before = menu->actions().value(0);
    static constexpr const char *ACTIONS[] = {"RECORDING_STOP", "RECORDING_PAUSE", "RECORDING_MUTE", "RECORDING_DRAW"};
    for (qsizetype i = 0; i < 4; ++i) {
        const QString label = st.recordingLabels.value(i);
        if (label.isEmpty())
            continue;
        auto *action = new QAction(label, menu);
        const char *name = ACTIONS[i];
        QObject::connect(action, &QAction::triggered, menu, [name]() { pushTrayAction(name); });
        menu->insertAction(before, action);
        st.recording.append(action);
    }
    if (const QString label = st.recordingLabels.value(4); !label.isEmpty()) {
        auto *camera = new QMenu(label, menu);
        auto *group = new QActionGroup(camera);
        static constexpr const char *SHOWN[] = {"CAMERA_BUBBLE", "CAMERA_WHOLE", "CAMERA_HIDDEN"};
        for (int i = 0; i < 3; ++i) {
            QAction *action = camera->addAction(st.recordingLabels.value(5 + i));
            action->setCheckable(true);
            action->setChecked(i == st.recordingShown);
            group->addAction(action);
            const char *name = SHOWN[i];
            QObject::connect(action, &QAction::triggered, menu, [name]() { pushTrayAction(name); });
        }
        menu->insertMenu(before, camera);
        st.recording.append(camera);
    }
    st.recording.append(menu->insertSeparator(before));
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
        st.plain = icon;
        tray->setIcon(icon);
        st.tooltip = tooltipStr;
        tray->setToolTip(st.recordingTip.isEmpty() ? tooltipStr : st.recordingTip);
        tray->setContextMenu(menu);
        QObject::connect(tray, &QSystemTrayIcon::activated, tray, [](QSystemTrayIcon::ActivationReason reason) {
            if (reason == QSystemTrayIcon::Trigger || reason == QSystemTrayIcon::DoubleClick)
                pushTrayAction("CLICKED");
        });

        st.icon = tray;
        st.menu = menu;
        st.takePhotoAction = takePhoto;
        st.scanDocumentAction = scanDoc;
        st.findPhoneAction = findPhone;
        st.openLinkAction = openLink;
        st.pauseAction = pause;
        st.recording.clear();
        showRecording();
        tray->show();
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
        auto &st = linuxTray();
        st.tooltip = tooltipStr;
        if (st.icon && st.recordingTip.isEmpty())
            st.icon->setToolTip(tooltipStr);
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

void linux_tray_set_recording(const rust::Vec<rust::String> &labels, int32_t shown, rust::Str tip)
{
    QStringList texts;
    for (const auto &label : labels)
        texts.append(QString::fromUtf8(label.data(), static_cast<qsizetype>(label.size())));
    const QString tipStr = QString::fromUtf8(tip.data(), static_cast<qsizetype>(tip.size()));
    runOnQtMainThread([texts, shown, tipStr]() {
        auto &st = linuxTray();
        if (std::exchange(st.recordingTip, tipStr) != tipStr && st.icon)
            st.icon->setToolTip(tipStr.isEmpty() ? st.tooltip : tipStr);
        if (st.recordingLabels == texts && st.recordingShown == shown)
            return;
        st.recordingLabels = texts;
        st.recordingShown = shown;
        showRecording();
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
