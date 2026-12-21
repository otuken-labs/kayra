mod app;
mod backend;
mod state;
mod theme;
mod tray;

use gpui_kit::{
    AppContext as _, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, point, px, size,
};
use otuken_core::fs_utils::ensure_valid_cwd;

use crate::app::KayraApp;

fn main() {
    ensure_valid_cwd();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1240.), px(790.)),
                    cx,
                ))),
                window_background: WindowBackgroundAppearance::Blurred,
                titlebar: Some(TitlebarOptions {
                    title: None,
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.), px(14.))),
                }),
                ..Default::default()
            };
            let task = gpui_kit::open_window(options, cx, |_, cx| cx.new(KayraApp::new));
            cx.spawn(async move |_cx| {
                if let Err(err) = task.await {
                    eprintln!("kayra-gui: failed to open window: {err:#}");
                }
            })
            .detach();
        });
}
