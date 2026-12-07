#![windows_subsystem = "windows"]

mod app;

fn main() {
    if std::env::var_os("SLINT_BACKEND").is_none() {
        let _ = slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into())
            .select();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    app::run(sound::cli::parse_autoplay(&args));
}
