// Prevents an extra console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // WebKitGTK's DMA-BUF renderer makes windows freeze or go blank on many NVIDIA setups and
    // under remote desktop (xrdp/VNC). Turning it off costs little for a forms-and-tables app.
    // Respect an explicit setting from the user.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    ecombites_oms_desktop_lib::run()
}
