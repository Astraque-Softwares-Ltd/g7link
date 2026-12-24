// SPDX-License-Identifier: GPL-3.0-or-later
//! The command palette, and what its results do.

use std::pin::Pin;

use cxx_qt_lib::QString;
use g7link_core::DeviceId;

use super::{any_thread::open_dialer, qobject};
use crate::core_host;

impl qobject::AppController {
    pub fn open_command_palette(mut self: Pin<&mut Self>) {
        let results = crate::command_palette::open();
        self.as_mut().set_command_palette_results(QString::from(&results));
        self.as_mut().set_command_palette_open(true);
        self.activate_requested();
    }

    pub fn close_command_palette(self: Pin<&mut Self>) {
        crate::command_palette::close();
        self.set_command_palette_open(false);
    }

    pub fn search_command_palette(self: Pin<&mut Self>, query: &QString) {
        let results = crate::command_palette::search(&String::from(query));
        self.set_command_palette_results(QString::from(&results));
    }

    pub fn note_command_palette_shown(self: Pin<&mut Self>) {
        let ms = crate::command_palette::mark_shown();
        self.set_command_palette_open_ms(ms);
    }

    pub fn run_command_palette(mut self: Pin<&mut Self>, id: &QString) {
        let action = crate::command_palette::execute(&String::from(id));
        self.as_mut().set_command_palette_open(false);
        let Some(action) = action else { return };
        use crate::command_palette::PaletteUiAction;
        match action {
            PaletteUiAction::NavigatePage { page, device_index } => {
                if let Some(idx) = device_index {
                    self.as_mut().set_current_device(idx as i32);
                }
                self.as_mut().set_current_page(QString::from(&page));
                self.activate_requested();
            }
            PaletteUiAction::StartChat { device_id, number, name } => {
                if let Ok(dev) = device_id.parse::<DeviceId>() {
                    if let Some(idx) =
                        core_host::host().hub.read(|s| s.devices.iter().position(|d| d.id == dev))
                    {
                        self.as_mut().set_current_device(idx as i32);
                    }
                    crate::messages::open_device(dev);
                    crate::messages::start_chat(dev, number, name);
                }
                self.as_mut().set_current_page(QString::from("messages"));
                self.activate_requested();
            }
            PaletteUiAction::OpenDialer { device_id, number } => {
                if let Ok(dev) = device_id.parse::<DeviceId>() {
                    open_dialer(dev, &number);
                }
            }
            PaletteUiAction::OpenHandoffFilePicker { device_index } => {
                if let Some(idx) = device_index {
                    self.as_mut().set_current_device(idx as i32);
                }
                self.as_mut().set_current_page(QString::from("home"));
                self.as_mut().activate_requested();
                self.handoff_file_picker_requested();
            }
            PaletteUiAction::OpenDoctor => {
                self.run_doctor();
            }
            PaletteUiAction::OpenPairing | PaletteUiAction::OpenWalkthrough => {
                self.as_mut().set_current_page(QString::from("home"));
                self.activate_requested();
            }
        }
    }
}
