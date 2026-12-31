fn main() {
    // 用微软加载器的静态版，这样不用再带一个 WebView2Loader.dll。
    // 文件在 webview2-com-sys 里，它自己只在用微软的编译器时才选静态版。缺的几个函数补在 src/loader.rs
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        println!("cargo:rustc-link-lib=static:+whole-archive,+verbatim=WebView2LoaderStatic.lib");
    }
    tauri_build::build()
}
