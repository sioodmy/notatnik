#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    sputnik_desktop::sync_service::run(std::env::args_os().nth(1).as_deref())
}
