// SPDX-License-Identifier: GPL-3.0-or-later
//! `Messages`: a phone's conversations (JSON QML reads) and, as a list model,
//! the open one's messages for the Messages page, and what the page asks of
//! them. The model changes only the rows that differ, so the page keeps its
//! place and its bubbles.

mod rows;

use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant};
use serde_json::Value;

use self::rows::{MessageRow, Step};
use crate::{messages, state::Changes};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel;

        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    unsafe extern "RustQt" {
        /// Its rows are the open conversation's messages, oldest first.
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qml_singleton]
        /// The phone shown.
        #[qproperty(QString, device)]
        /// "idle", "loading", "ready", "offline", "off", "unsupported" or "failed".
        #[qproperty(QString, status)]
        /// Conversations (JSON): chats on the phone now (`section` "live"),
        /// then texts and kept chats ("kept"), each newest first.
        #[qproperty(QString, threads)]
        /// Rows in the "live" section.
        #[qproperty(i32, live_count, cxx_name = "liveCount")]
        /// Unread messages in the list.
        #[qproperty(i32, unread_count, cxx_name = "unreadCount")]
        /// The phone is connected.
        #[qproperty(bool, online)]
        /// The open conversation's ID ("" for none).
        #[qproperty(QString, thread)]
        /// The open conversation's row (JSON, `null` for none), also for a
        /// chat cleared on the phone that the list no longer has.
        #[qproperty(QString, current)]
        /// How many of its messages are shown.
        #[qproperty(i32, count)]
        /// Older messages can be loaded.
        #[qproperty(bool, more)]
        #[qproperty(bool, loading_older, cxx_name = "loadingOlder")]
        #[qproperty(bool, sending)]
        /// A number pre-filled in the new-message box ("" for none).
        #[qproperty(QString, compose_to, cxx_name = "composeTo")]
        #[qproperty(QString, compose_name, cxx_name = "composeName")]
        /// Active app filter ("" = All, "sms" = SMS only, or package name).
        #[qproperty(QString, app_filter, cxx_name = "appFilter")]
        /// Filter chips JSON array (`[{ key, label }, ...]`).
        #[qproperty(QString, available_apps, cxx_name = "availableApps")]
        /// True when at least one MessagingStyle chat thread exists for this phone.
        #[qproperty(bool, has_chat_threads, cxx_name = "hasChatThreads")]
        /// True when the open conversation is a MessagingStyle chat thread (`chat:...`).
        #[qproperty(bool, current_is_chat, cxx_name = "currentIsChat")]
        /// Display name of the open conversation's app ("SMS", "WhatsApp", etc.).
        #[qproperty(QString, current_app_name, cxx_name = "currentAppName")]
        /// True when the open conversation supports sending/replying right now.
        #[qproperty(bool, current_can_reply, cxx_name = "currentCanReply")]
        /// True when the open conversation is a group thread.
        #[qproperty(bool, current_is_group, cxx_name = "currentIsGroup")]
        /// True when an image is staged in the composer for MMS.
        #[qproperty(bool, has_attachment, cxx_name = "hasAttachment")]
        /// File URL (`file:///...`) for previewing the staged attachment.
        #[qproperty(QString, attachment_preview, cxx_name = "attachmentPreview")]
        /// File name of the staged attachment.
        #[qproperty(QString, attachment_name, cxx_name = "attachmentName")]
        /// Human-readable size of the staged attachment (e.g. "245 KB").
        #[qproperty(QString, attachment_size, cxx_name = "attachmentSize")]
        /// Non-empty when the staged attachment exceeds the 900 KB MMS limit or is invalid.
        #[qproperty(QString, attachment_error, cxx_name = "attachmentError")]
        type Messages = super::MessagesRust;
    }

    impl cxx_qt::Threading for Messages {}
    impl cxx_qt::Initialize for Messages {}

    // Inherited from QAbstractListModel.
    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(self: Pin<&mut Messages>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        #[cxx_name = "endInsertRows"]
        unsafe fn end_insert_rows(self: Pin<&mut Messages>);
        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(self: Pin<&mut Messages>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        #[cxx_name = "endRemoveRows"]
        unsafe fn end_remove_rows(self: Pin<&mut Messages>);
        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut Messages>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        unsafe fn end_reset_model(self: Pin<&mut Messages>);
        #[inherit]
        fn index(self: &Messages, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut Messages>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QList_i32,
        );
    }

    unsafe extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &Messages, index: &QModelIndex, role: i32) -> QVariant;
        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &Messages) -> QHash_i32_QByteArray;
        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &Messages, parent: &QModelIndex) -> i32;
        /// The row of a message, or -1.
        #[qinvokable]
        #[cxx_name = "rowOfId"]
        fn row_of_id(self: &Messages, id: &QString) -> i32;
        /// The ID of the message at `row` ("" for none).
        #[qinvokable]
        #[cxx_name = "idAt"]
        fn id_at(self: &Messages, row: i32) -> QString;
        /// All of a refresh's changes to the rows are in: the page puts the
        /// reader back where they were.
        #[qsignal]
        #[cxx_name = "rowsSettled"]
        fn rows_settled(self: Pin<&mut Messages>);
    }

    unsafe extern "RustQt" {
        /// Shows a phone's messages (reloads when it's the one shown).
        #[qinvokable]
        fn open(self: &Messages, device: &QString);
        #[qinvokable]
        #[cxx_name = "openThread"]
        fn open_thread(self: &Messages, thread: &QString);
        /// Opens an existing conversation with `number`, or starts a new one.
        #[qinvokable]
        #[cxx_name = "startChat"]
        fn start_chat(self: &Messages, device: &QString, number: &QString, name: &QString);
        #[qinvokable]
        #[cxx_name = "closeThread"]
        fn close_thread(self: &Messages);
        #[qinvokable]
        #[cxx_name = "loadOlder"]
        fn load_older(self: &Messages);
        /// Sends a text or inline chat reply in the open conversation.
        #[qinvokable]
        fn send(self: &Messages, body: &QString);
        /// Sends a text (and optional staged MMS attachment) to a number, starting a conversation.
        #[qinvokable]
        #[cxx_name = "sendTo"]
        fn send_to(self: &Messages, to: &QString, body: &QString);
        /// Reads the conversations (and the open one) again.
        #[qinvokable]
        fn refresh(self: &Messages);
        /// Puts text on this PC's clipboard (it isn't sent back to the phone).
        #[qinvokable]
        fn copy(self: &Messages, text: &QString);
        /// Filters the conversation list by app (`""` = All, `"sms"` = SMS, or package name).
        #[qinvokable]
        #[cxx_name = "filterByApp"]
        fn filter_by_app(self: &Messages, app: &QString);
        /// "Remove conversation": deletes a chat here and, while its
        /// notification is on the phone, clears it there.
        #[qinvokable]
        #[cxx_name = "deleteChatThread"]
        fn delete_chat_thread(self: &Messages, thread: &QString);
        /// Keeps a chat on this PC after its notification leaves the phone, or stops.
        #[qinvokable]
        #[cxx_name = "setKept"]
        fn set_kept(self: &Messages, thread: &QString, kept: bool);
        /// Stages an image file (from drag-and-drop or file picker) as an MMS attachment.
        #[qinvokable]
        #[cxx_name = "attachFile"]
        fn attach_file(self: &Messages, path_or_url: &QString) -> bool;
        /// Stages an image from the PC clipboard (`Ctrl+V`) as an MMS attachment.
        #[qinvokable]
        #[cxx_name = "pasteClipboardImage"]
        fn paste_clipboard_image(self: &Messages) -> bool;
        /// Clears any staged MMS image attachment.
        #[qinvokable]
        #[cxx_name = "clearAttachment"]
        fn clear_attachment(self: &Messages);
    }
}

#[derive(Default)]
pub struct MessagesRust {
    device: QString,
    status: QString,
    threads: QString,
    live_count: i32,
    unread_count: i32,
    online: bool,
    thread: QString,
    current: QString,
    count: i32,
    more: bool,
    loading_older: bool,
    sending: bool,
    compose_to: QString,
    compose_name: QString,
    app_filter: QString,
    available_apps: QString,
    has_chat_threads: bool,
    current_is_chat: bool,
    current_app_name: QString,
    current_can_reply: bool,
    current_is_group: bool,
    has_attachment: bool,
    attachment_preview: QString,
    attachment_name: QString,
    attachment_size: QString,
    attachment_error: QString,
    /// What was last shown, to change only what differs.
    last: Option<messages::View>,
    /// The messages in `last`, one row each.
    rows: Vec<MessageRow>,
}

/// Model roles (from Qt::UserRole).
const ID_ROLE: i32 = 0x0100;
const JSON_ROLE: i32 = ID_ROLE + 1;
const PREVIOUS_ROLE: i32 = ID_ROLE + 2;
const ROLES: [(i32, &str); 3] =
    [(ID_ROLE, "messageId"), (JSON_ROLE, "json"), (PREVIOUS_ROLE, "previousJson")];

impl cxx_qt::Initialize for qobject::Messages {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().set_status(QString::from("idle"));
        self.as_mut().set_threads(QString::from("[]"));
        self.as_mut().set_current(QString::from("null"));
        self.as_mut().set_available_apps(QString::from("[]"));
        super::subscribe(self.qt_thread(), Changes::MESSAGES, Self::update_view);
        self.update_view();
    }
}

impl qobject::Messages {
    fn update_view(mut self: Pin<&mut Self>) {
        let view = messages::view();
        if self.rust().last.as_ref() == Some(&view) {
            return;
        }
        let last = self.as_mut().rust_mut().last.take();
        // Compared as values: printing both lists to compare them cost more than the update.
        let differs = |f: fn(&messages::View) -> &Value| last.as_ref().is_none_or(|l| f(l) != f(&view));
        self.as_mut().set_device(QString::from(&view.device.map(|d| d.to_string()).unwrap_or_default()));
        self.as_mut().set_status(QString::from(view.status.as_str()));
        if differs(|v| &v.threads) {
            self.as_mut().set_threads(QString::from(&view.threads.to_string()));
        }
        self.as_mut().set_live_count(i32::try_from(view.live_count).unwrap_or(i32::MAX));
        self.as_mut().set_unread_count(i32::try_from(view.unread_count).unwrap_or(i32::MAX));
        self.as_mut().set_online(view.online);
        // Before the ID, so the page has the conversation when the ID says it changed.
        if differs(|v| &v.current) {
            self.as_mut().set_current(QString::from(&view.current.to_string()));
        }
        self.as_mut().set_thread(QString::from(view.thread.as_deref().unwrap_or_default()));
        // Before `more` and `loading_older`: with those new and the rows not laid
        // out yet, the page could take itself to be at the top and load again.
        if self.as_mut().update_rows(last.as_ref(), &view) {
            self.as_mut().rows_settled();
        }
        self.as_mut().set_more(view.more);
        self.as_mut().set_loading_older(view.loading_older);
        self.as_mut().set_sending(view.sending);
        self.as_mut().set_compose_to(QString::from(view.compose_to.as_deref().unwrap_or_default()));
        self.as_mut().set_compose_name(QString::from(view.compose_name.as_deref().unwrap_or_default()));
        self.as_mut().set_app_filter(QString::from(&view.app_filter));
        if differs(|v| &v.available_apps) {
            self.as_mut().set_available_apps(QString::from(&view.available_apps.to_string()));
        }
        self.as_mut().set_has_chat_threads(view.has_chat_threads);
        self.as_mut().set_current_is_chat(view.current_is_chat);
        self.as_mut().set_current_app_name(QString::from(&view.current_app_name));
        self.as_mut().set_current_can_reply(view.current_can_reply);
        self.as_mut().set_current_is_group(view.current_is_group);
        self.as_mut().set_has_attachment(view.has_attachment);
        self.as_mut().set_attachment_preview(QString::from(&view.attachment_preview));
        self.as_mut().set_attachment_name(QString::from(&view.attachment_name));
        self.as_mut().set_attachment_size(QString::from(&view.attachment_size));
        self.as_mut().set_attachment_error(QString::from(&view.attachment_error));
        self.as_mut().rust_mut().last = Some(view);
    }

    /// Takes the rows from `last` to `view`; false when nothing about them changed.
    fn update_rows(mut self: Pin<&mut Self>, last: Option<&messages::View>, view: &messages::View) -> bool {
        let old = last.map(|l| rows::messages_in(&l.messages)).unwrap_or_default();
        let new = rows::messages_in(&view.messages);
        if old == new {
            return false;
        }
        let same_thread = last.is_some_and(|l| l.thread == view.thread);
        let from = if same_thread && !rows::repeats_an_id(old) && !rows::repeats_an_id(new) {
            old
        } else {
            self.as_mut().clear_rows();
            &[]
        };
        let previous = rows::previous_of(new);
        for step in rows::row_steps(from, new) {
            self.as_mut().apply_step(step, new, &previous);
        }
        // Of the rows that stayed, those with another message above them now.
        for (row, above) in previous.into_iter().enumerate() {
            if self.rows[row].previous != above {
                self.as_mut().rust_mut().rows[row].previous = above;
                self.as_mut().row_changed(row, PREVIOUS_ROLE);
            }
        }
        let count = self.row_count(&QModelIndex::default());
        self.set_count(count);
        true
    }

    /// Lets go of every row, before another conversation's come in. A reset with
    /// those in place would show the list at its top for a moment, and at its
    /// top the page loads older messages.
    fn clear_rows(mut self: Pin<&mut Self>) {
        if self.rows.is_empty() {
            return;
        }
        // SAFETY: begin/end are balanced and the rows change between them.
        unsafe {
            self.as_mut().begin_reset_model();
            self.as_mut().rust_mut().rows.clear();
            self.as_mut().end_reset_model();
        }
    }

    fn apply_step(mut self: Pin<&mut Self>, step: Step, new: &[Value], previous: &[String]) {
        let root = QModelIndex::default();
        match step {
            Step::Remove(row) => {
                // SAFETY: the row exists; begin/end are balanced.
                unsafe {
                    self.as_mut().begin_remove_rows(&root, row as i32, row as i32);
                    self.as_mut().rust_mut().rows.remove(row);
                    self.as_mut().end_remove_rows();
                }
            }
            Step::Insert { first, last } => {
                let rows: Vec<MessageRow> =
                    (first..=last).map(|row| MessageRow::new(&new[row], previous[row].clone())).collect();
                // SAFETY: first <= len; begin/end are balanced.
                unsafe {
                    self.as_mut().begin_insert_rows(&root, first as i32, last as i32);
                    self.as_mut().rust_mut().rows.splice(first..first, rows);
                    self.as_mut().end_insert_rows();
                }
            }
            Step::Change(row) => {
                self.as_mut().rust_mut().rows[row].json = new[row].to_string();
                self.row_changed(row, JSON_ROLE);
            }
        }
    }

    fn row_changed(self: Pin<&mut Self>, row: usize, role: i32) {
        let index = self.index(row as i32, 0, &QModelIndex::default());
        let mut roles = QList::<i32>::default();
        roles.append(role);
        self.data_changed(&index, &index, &roles);
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(row) = usize::try_from(index.row()).ok().and_then(|row| self.rows.get(row)) else {
            return QVariant::default();
        };
        let text = match role {
            ID_ROLE => &row.id,
            JSON_ROLE => &row.json,
            PREVIOUS_ROLE => &row.previous,
            _ => return QVariant::default(),
        };
        QVariant::from(&QString::from(text))
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        for (role, name) in ROLES {
            roles.insert(role, QByteArray::from(name));
        }
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rows.len()).unwrap_or(i32::MAX)
    }

    pub fn row_of_id(&self, id: &QString) -> i32 {
        let id = String::from(id);
        self.rows.iter().position(|row| row.id == id).map_or(-1, |row| row as i32)
    }

    pub fn id_at(&self, row: i32) -> QString {
        let row = usize::try_from(row).ok().and_then(|row| self.rows.get(row));
        row.map(|row| QString::from(&row.id)).unwrap_or_default()
    }

    pub fn open(&self, device: &QString) {
        if let Some(device) = super::parse_device(device) {
            messages::open_device(device);
        }
    }

    pub fn open_thread(&self, thread: &QString) {
        messages::open_thread(String::from(thread));
    }

    pub fn start_chat(&self, device: &QString, number: &QString, name: &QString) {
        if let Some(device) = super::parse_device(device) {
            messages::start_chat(device, String::from(number), String::from(name));
        }
    }

    pub fn close_thread(&self) {
        messages::close_thread();
    }

    pub fn load_older(&self) {
        messages::load_older();
    }

    pub fn send(&self, body: &QString) {
        messages::send(String::from(body));
    }

    pub fn refresh(&self) {
        messages::reload();
    }

    /// The button that asked says "Copied" itself.
    pub fn copy(&self, text: &QString) {
        crate::copy::copy_text(String::from(text));
    }

    pub fn send_to(&self, to: &QString, body: &QString) {
        let (to, body) = (String::from(to), String::from(body));
        let to: Vec<String> =
            to.split([',', ';']).map(str::trim).filter(|t| !t.is_empty()).map(Into::into).collect();
        if !to.is_empty() {
            messages::send_to(to, body);
        }
    }

    pub fn filter_by_app(&self, app: &QString) {
        messages::set_app_filter(String::from(app));
    }

    pub fn delete_chat_thread(&self, thread: &QString) {
        messages::delete_chat_thread(String::from(thread));
    }

    pub fn set_kept(&self, thread: &QString, kept: bool) {
        messages::set_chat_kept(String::from(thread), kept);
    }

    pub fn attach_file(&self, path_or_url: &QString) -> bool {
        messages::attach_file(String::from(path_or_url))
    }

    pub fn paste_clipboard_image(&self) -> bool {
        messages::paste_clipboard_image()
    }

    pub fn clear_attachment(&self) {
        messages::clear_attachment();
    }
}
