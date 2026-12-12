//! RigControl tray icon.
//!
//! Left-click: a small panel (temperatures, profile, lights, iPad QR code) next to the
//! clock. "Open RigControl" opens the full app window. Both show the web app the service
//! serves on 127.0.0.1, so there's one interface to keep right.
//!
//! Cost: while nothing is open this is just an icon (a few MB). Each window's web view is
//! dropped when it closes, so its memory goes back to Windows.

#![windows_subsystem = "windows"]

use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tao::window::{Window, WindowBuilder, WindowId};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::{WebContext, WebView, WebViewBuilder};

const PORT: u16 = 47200;
const PANEL_W: f64 = 380.0;
const PANEL_H: f64 = 560.0;

enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    /// A message from a web page: "open", "open:<page>", "close".
    Page(String),
}

struct Open {
    window: Window,
    _view: WebView,
}

fn token() -> Option<String> {
    let base = std::env::var_os("ProgramData").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\ProgramData".into());
    std::fs::read_to_string(base.join("RigControl").join("ui-token")).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

fn app_url(view: Option<&str>, page: Option<&str>) -> String {
    let q = view.map(|v| format!("?view={v}")).unwrap_or_default();
    let mut h = format!("t={}", token().unwrap_or_default());
    if let Some(p) = page {
        h.push_str(&format!("&page={p}"));
    }
    format!("http://127.0.0.1:{PORT}/{q}#{h}")
}

fn icon() -> Icon {
    Icon::from_rgba(icon_pixels(), 32, 32).expect("icon")
}

/// Oak rounded square with a white hub, drawn in code so there's no image file to ship.
fn icon_pixels() -> Vec<u8> {
    const N: u32 = 32;
    let mut px = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let r = 7.0;
            let cx = fx.clamp(r, N as f32 - r);
            let cy = fy.clamp(r, N as f32 - r);
            let inside = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() <= r;
            let d = ((fx - 16.0).powi(2) + (fy - 16.0).powi(2)).sqrt();
            let spoke = (fx - 16.0).abs() < 1.6 && (d > 7.0 && d < 12.0) || (fy - 16.0).abs() < 1.6 && (d > 7.0 && d < 12.0);
            let hub = (d - 4.5).abs() < 1.7;
            px.extend_from_slice(&if !inside {
                [0, 0, 0, 0]
            } else if hub || spoke {
                [255, 255, 255, 255]
            } else {
                [0xB4, 0x87, 0x5A, 255]
            });
        }
    }
    px
}

/// Per-user folder for the web view's data (WebView2 can't write next to the program in
/// Program Files) and the tray's small log.
fn user_dir() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("RigControl")
}

fn log(msg: &str) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(user_dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(user_dir().join("tray.log")) {
        let _ = writeln!(f, "{msg}");
    }
}

fn build_view(window: &Window, url: &str, proxy: tao::event_loop::EventLoopProxy<UserEvent>, ctx: &mut WebContext) -> Option<WebView> {
    let r = WebViewBuilder::new_with_web_context(ctx)
        .with_url(url)
        .with_background_color((0xF6, 0xF4, 0xEF, 0xFF))
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(UserEvent::Page(req.body().clone()));
        })
        .build(window);
    if let Err(e) = &r {
        log(&format!("Couldn't create the window's web view: {e}"));
    }
    r.ok()
}

fn open_main(target: &EventLoopWindowTarget<UserEvent>, proxy: &tao::event_loop::EventLoopProxy<UserEvent>, page: Option<&str>, ctx: &mut WebContext) -> Option<Open> {
    let window = WindowBuilder::new()
        .with_title("RigControl")
        .with_inner_size(LogicalSize::new(1220.0, 860.0))
        .with_min_inner_size(LogicalSize::new(420.0, 480.0))
        .with_window_icon(tao::window::Icon::from_rgba(icon_rgba(), 32, 32).ok())
        .build(target)
        .ok()?;
    let view = build_view(&window, &app_url(None, page), proxy.clone(), ctx)?;
    Some(Open { window, _view: view })
}

fn icon_rgba() -> Vec<u8> {
    icon_pixels()
}

fn open_panel(target: &EventLoopWindowTarget<UserEvent>, proxy: &tao::event_loop::EventLoopProxy<UserEvent>, anchor: Option<tray_icon::Rect>, ctx: &mut WebContext) -> Option<Open> {
    let window = WindowBuilder::new()
        .with_title("RigControl")
        .with_inner_size(LogicalSize::new(PANEL_W, PANEL_H))
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top(true)
        .with_visible(false)
        .build(target)
        .ok()?;
    // Sit just above the tray icon, inside the screen.
    let scale = window.scale_factor();
    let (w, h) = ((PANEL_W * scale) as i32, (PANEL_H * scale) as i32);
    let mon = window.current_monitor();
    let (mx, my, mw, mh) = mon.as_ref().map_or((0, 0, 1920, 1080), |m| (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32));
    let (ax, ay) = anchor.map_or((mx + mw - 20, my + mh - 60), |r| (r.position.x as i32 + r.size.width as i32 / 2, r.position.y as i32));
    let x = (ax - w / 2).clamp(mx + 8, mx + mw - w - 8);
    let y = (ay - h - 12).clamp(my + 8, my + mh - h - 8);
    window.set_outer_position(PhysicalPosition::new(x, y));
    let view = build_view(&window, &app_url(Some("tray"), None), proxy.clone(), ctx)?;
    window.set_visible(true);
    window.set_focus();
    Some(Open { window, _view: view })
}

fn single_instance() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "Local\\RigControlTray".encode_utf16().chain(Some(0)).collect();
    let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    !h.is_null() && unsafe { GetLastError() } != ERROR_ALREADY_EXISTS
}

fn main() {
    if !single_instance() {
        return;
    }
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    {
        let p = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            let _ = p.send_event(UserEvent::Tray(e));
        }));
        let p = proxy.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let _ = p.send_event(UserEvent::Menu(e));
        })));
    }

    let open_item = MenuItem::new("Open RigControl", true, None);
    let quit_item = MenuItem::new("Close the tray icon (service keeps running)", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[&open_item, &PredefinedMenuItem::separator(), &quit_item]);

    let mut ctx = WebContext::new(Some(user_dir().join("WebView2")));
    let mut tray: Option<TrayIcon> = None;
    let mut panel: Option<Open> = None;
    let mut main_win: Option<Open> = None;
    let mut panel_closed_at = std::time::Instant::now();

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        let close = |w: &Option<Open>, id: WindowId| w.as_ref().is_some_and(|o| o.window.id() == id);
        match event {
            Event::NewEvents(StartCause::Init) => {
                tray = TrayIconBuilder::new()
                    .with_icon(icon())
                    .with_tooltip("RigControl")
                    .with_menu(Box::new(menu.clone()))
                    .with_menu_on_left_click(false)
                    .build()
                    .ok();
            }
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. })) => {
                if panel.is_some() {
                    panel = None;
                } else if panel_closed_at.elapsed().as_millis() > 300 {
                    // (A click on the icon first takes focus from the panel and closes it;
                    // don't reopen it straight away.)
                    panel = open_panel(target, &proxy, Some(rect), &mut ctx);
                }
            }
            Event::UserEvent(UserEvent::Menu(e)) => {
                if e.id == open_item.id() {
                    match &main_win {
                        Some(o) => o.window.set_focus(),
                        None => main_win = open_main(target, &proxy, None, &mut ctx),
                    }
                } else if e.id == quit_item.id() {
                    tray = None;
                    *flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::Page(msg)) => {
                if msg == "close" {
                    panel = None;
                } else if let Some(rest) = msg.strip_prefix("open") {
                    panel = None;
                    let page = rest.strip_prefix(':').filter(|p| p.chars().all(|c| c.is_ascii_lowercase()));
                    main_win = None;
                    main_win = open_main(target, &proxy, page, &mut ctx);
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::Focused(false), .. } if close(&panel, window_id) => {
                panel = None;
                panel_closed_at = std::time::Instant::now();
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                if close(&panel, window_id) {
                    panel = None;
                }
                if close(&main_win, window_id) {
                    main_win = None; // dropping the web view frees its memory
                }
            }
            _ => {}
        }
        let _ = &tray;
    });
}
