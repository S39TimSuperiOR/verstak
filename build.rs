// Иконка и сведения о программе внутри Verstak.exe (видны в Проводнике и в «Свойствах»).
// Если нет компилятора ресурсов Windows (rc.exe из Windows SDK), сборка всё равно пройдёт — просто без иконки у exe.
fn main() {
    println!("cargo:rerun-if-changed=assets/verstak.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/verstak.ico")
            .set("ProductName", "Verstak")
            .set("FileDescription", "Verstak - project workbench")
            .set("LegalCopyright", "Timur Nishanbayev");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Иконка exe не встроена (нет rc.exe?): {e}");
        }
    }
}
