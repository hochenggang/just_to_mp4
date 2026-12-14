// 把 Windows 图标资源编进 exe：Explorer 里显示的就是它。
// 资源 ID 必须是 1 —— gpui 的 Windows 后端用 LoadImageW(.., PCWSTR(1), ..) 取窗口/任务栏图标。
fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=app.rc");
        println!("cargo:rerun-if-changed=icon.ico");
        embed_resource::compile("app.rc", embed_resource::NONE)
            .manifest_required()
            .expect("嵌入 Windows 图标失败（需要 rc.exe，通常随 MSVC Build Tools 提供）");
    }
}
