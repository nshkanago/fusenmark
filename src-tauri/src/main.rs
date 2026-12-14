// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // AI（Claude など）から呼ばれたときは、付箋を開かずに窓口だけを動かす
    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        return md_fusen_lib::mcp::run();
    }
    md_fusen_lib::run()
}
