#[cfg(target_os = "macos")]
mod macos_tray {
    use otuken_core::fs_utils::format_bytes;
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

    /// Events emitted by the macOS top menu bar status item.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TrayCommand {
        OpenWindow,
        RefreshAll,
        Quit,
    }

    pub struct MacOsTray {
        tray: TrayIcon,
        open_id: MenuId,
        refresh_id: MenuId,
        quit_id: MenuId,
    }

    impl MacOsTray {
        pub fn new() -> Option<Self> {
            let menu = Menu::new();
            let open_item = MenuItem::new("Open Kayra", true, None);
            let refresh_item = MenuItem::new("Refresh All", true, None);
            let quit_item = MenuItem::new("Quit Kayra", true, None);
            let _ = menu.append(&open_item);
            let _ = menu.append(&refresh_item);
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&quit_item);

            let icon = build_template_icon().ok()?;
            let tray = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("Kayra — macOS Developer Toolbox")
                .with_icon_templated(icon)
                .with_title(" Kayra")
                .build()
                .ok()?;

            Some(Self {
                tray,
                open_id: open_item.id().clone(),
                refresh_id: refresh_item.id().clone(),
                quit_id: quit_item.id().clone(),
            })
        }

        pub fn update_status(&self, pending_updates: usize, reclaimable_bytes: u64) {
            let title = format_tray_title(pending_updates, reclaimable_bytes);
            self.tray.set_title(Some(title));
        }

        pub fn poll_command(&self) -> Option<TrayCommand> {
            if let Ok(event) = MenuEvent::receiver().try_recv() {
                if event.id == self.open_id {
                    return Some(TrayCommand::OpenWindow);
                }
                if event.id == self.refresh_id {
                    return Some(TrayCommand::RefreshAll);
                }
                if event.id == self.quit_id {
                    return Some(TrayCommand::Quit);
                }
            }
            if let Ok(TrayIconEvent::DoubleClick { .. }) = TrayIconEvent::receiver().try_recv() {
                return Some(TrayCommand::OpenWindow);
            }
            None
        }
    }

    pub fn format_tray_title(pending_updates: usize, reclaimable_bytes: u64) -> String {
        let mut parts = Vec::new();
        if pending_updates > 0 {
            let word = if pending_updates == 1 {
                "update"
            } else {
                "updates"
            };
            parts.push(format!("{pending_updates} {word}"));
        }
        if reclaimable_bytes >= 1024 * 1024 {
            parts.push(format_bytes(reclaimable_bytes));
        }
        if parts.is_empty() {
            " ✓".to_string()
        } else {
            format!(" {}", parts.join(" · "))
        }
    }

    /// Generate a crisp 32×32 monochrome template diamond emblem for the macOS menu bar.
    fn build_template_icon() -> Result<Icon, tray_icon::BadIcon> {
        let size = 32_u32;
        let mut rgba = vec![0_u8; (size * size * 4) as usize];
        let center = 15.5_f32;
        for y in 0..size {
            for x in 0..size {
                #[allow(clippy::cast_precision_loss)]
                let dx = (x as f32 - center).abs();
                #[allow(clippy::cast_precision_loss)]
                let dy = (y as f32 - center).abs();
                let manhattan = dx + dy;
                // Crisp outer diamond ring + inner core dot
                let on_ring = (8.0..=11.5).contains(&manhattan);
                let on_core = manhattan <= 3.5;
                if on_ring || on_core {
                    let idx = ((y * size + x) * 4) as usize;
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = 255;
                }
            }
        }
        Icon::from_rgba(rgba, size, size)
    }
}

#[cfg(target_os = "macos")]
pub use macos_tray::{MacOsTray, TrayCommand};
