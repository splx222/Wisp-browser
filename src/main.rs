#![windows_subsystem = "windows"]

mod app_info;
mod block;
mod budget;
mod ext;
mod ghost;
mod storage;
mod tabs;
mod ui;
mod update;
mod web;
mod window;

use ui::win;

fn main() {
    let opt = app_info::init(std::env::args().skip(1));
    win::init_com(true);
    storage::prepare();

    // One Wisp per data folder. A second start hands its URLs to the first.
    let class = match &opt.data_dir {
        None => format!("{}Window", app_info::NAME),
        Some(d) => {
            let h = d.to_string_lossy().to_lowercase().bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
            format!("{}Window-{h:x}", app_info::NAME)
        }
    };
    let Some(single) = win::Single::acquire(&format!("Local\\{class}")) else {
        if let Some(h) = win::find_window(&class) {
            if opt.urls.is_empty() {
                win::send_url(h, "");
            }
            for u in &opt.urls {
                win::send_url(h, u);
            }
        }
        return;
    };

    if web::runtime_version().is_none() {
        let name = app_info::NAME;
        let get = win::dialog(
            name,
            "One Windows component is missing",
            &format!(
                "{name} shows pages with the Microsoft Edge WebView2 Runtime, and this PC doesn't have it. \
                 Install it from Microsoft (choose the Evergreen Bootstrapper), then start {name} again."
            ),
            "Open the download page",
        );
        if get {
            win::shell_open(app_info::RUNTIME_URL);
        }
        return;
    }
    let restart = window::run(&class);
    // The next Wisp has to find the place free.
    drop(single);
    if restart {
        update::relaunch();
    }
}
