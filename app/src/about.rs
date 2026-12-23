//! The About window, behind the "?" at the top right: what thrivePaint is, which one, and what it
//! runs on, to copy when something goes wrong.

use crate::app::{later, App};
use gtk::{glib, prelude::*};
use std::rc::Rc;
use thrivepaint_core::card;

/// What it is made with, and for what.
const BUILT_ON: &[&str] = &[
    "GTK 4, Pango and Cairo: the window and its text",
    "wgpu, through Vulkan: effects and 3D models on the graphics card",
    "Little CMS: color profiles",
    "libheif: HEIC and AVIF",
    "libjxl: JPEG XL",
    "libwebp: WebP",
    "libtiff: TIFF",
    "jxrlib: JPEG XR",
    "bcdec_rs: DDS",
    "image, png and gif: PNG, JPEG, BMP, GIF and TGA",
    "Assimp and Open CASCADE: 3D model files",
    "Manifold: cutting and joining solids",
    "SANE: scanners",
    "rayon: all of the processor at once",
];

pub fn open(app: &Rc<App>) {
    let w = gtk::AboutDialog::builder()
        .transient_for(&app.win)
        .modal(true)
        // Tall enough for the credits without scrolling.
        .default_height(640)
        .program_name("thrivePaint")
        .version(env!("CARGO_PKG_VERSION"))
        .logo_icon_name(crate::ID)
        .comments("A paint program for thriveOS: layers, adjustments and effects, .pdn files, and 3D models to turn, paint on and print.")
        .website("https://github.com/nerfarrow/thrivepaint")
        .website_label("Its source code")
        .license_type(gtk::License::Gpl30)
        .copyright("© 2026 nerfarrow")
        .authors(["nerfarrow"])
        .system_information(system("looking…"))
        .build();
    w.add_credit_section("Written with", &["Claude (Anthropic)"]);
    w.add_credit_section("Built on", BUILT_ON);
    w.present();
    // Which graphics card there is is asked of Vulkan beside the window: that can take a moment.
    let w = w.downgrade();
    glib::spawn_future_local(async move {
        let name = later(card::name).await.ok().flatten();
        let name = name.unwrap_or_else(|| "none found: effects are worked out by the processor".into());
        if let Some(w) = w.upgrade() {
            w.set_system_information(Some(&system(&name)));
        }
    });
}

/// The version, and what it runs on.
fn system(card: &str) -> String {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let field = |text: &str, key: &str| text.lines().find_map(|l| l.strip_prefix(key)).map(|v| v.trim_start_matches([' ', '\t', ':', '=']).trim().trim_matches('"').to_string());
    // In a Flatpak /etc is the runtime's, and the computer's own is under /run/host.
    let flatpak = std::path::Path::new("/.flatpak-info").exists();
    let os = ["/run/host/os-release", "/etc/os-release"].iter().filter(|p| flatpak || **p == "/etc/os-release").find_map(|p| field(&read(p), "PRETTY_NAME")).unwrap_or_else(|| "Linux".into());
    let os = if flatpak { format!("{os}, in a Flatpak") } else { os };
    let kernel = read("/proc/sys/kernel/osrelease");
    let memory = field(&read("/proc/meminfo"), "MemTotal").and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok());
    let memory = memory.map_or("not known".into(), |kb| format!("{:.1} GB", kb / 1024.0 / 1024.0));
    let session = if std::env::var_os("WAYLAND_DISPLAY").is_some() { "Wayland" } else { "X11" };
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok().filter(|d| !d.is_empty()).map_or(session.to_string(), |d| format!("{d}, on {session}"));
    let cpu = field(&read("/proc/cpuinfo"), "model name").or_else(|| field(&read("/proc/cpuinfo"), "Model")).unwrap_or_else(|| std::env::consts::ARCH.into());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    format!(
        "thrivePaint {}\nGraphics card: {card}\nProcessor: {cpu}, {threads} threads\nMemory: {memory}\nSystem: {os}, Linux {}\nDesktop: {desktop}\nGTK: {}.{}.{}",
        env!("CARGO_PKG_VERSION"),
        kernel.trim(),
        gtk::major_version(),
        gtk::minor_version(),
        gtk::micro_version()
    )
}
