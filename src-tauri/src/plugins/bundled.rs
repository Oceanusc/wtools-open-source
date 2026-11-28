use super::archive;

pub(super) const EXAMPLE_NAME: &str = "wtools-text-workbench";

pub(super) fn example_archive() -> Result<Vec<u8>, String> {
    archive::embedded_zip(&[
        ("plugin.json", include_bytes!("../../../examples/text-workbench/plugin.json")),
        ("index.html", include_bytes!("../../../examples/text-workbench/index.html")),
    ])
}

pub(super) fn example_icon() -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    format!("data:image/png;base64,{}", STANDARD.encode(include_bytes!("../../../ui/assets/mark.png")))
}
