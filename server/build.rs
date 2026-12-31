fn main() {
    // 网页文件编译时打包进程序；它们变了要重新编译
    println!("cargo:rerun-if-changed=../dist");
    println!("cargo:rerun-if-changed=build.rs");
}
