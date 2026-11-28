use tauri::image::Image;

#[derive(Clone, Copy)]
pub(crate) enum MenuIcon {
    Copy,
    Delete,
    Folder,
    Front,
    GameMode,
    Hide,
    Info,
    Keyboard,
    Panel,
    Paste,
    Pin,
    Quit,
    RecentRemove,
    Restart,
    Settings,
    Shield,
    Show,
    Unpin,
}

impl MenuIcon {
    pub(crate) fn image(self) -> Option<Image<'static>> {
        let png: &[u8] = match self {
            Self::Copy => include_bytes!("../../icons/menu/copy.png"),
            Self::Delete => include_bytes!("../../icons/menu/delete.png"),
            Self::Folder => include_bytes!("../../icons/menu/folder.png"),
            Self::Front => include_bytes!("../../icons/menu/front.png"),
            Self::GameMode => include_bytes!("../../icons/menu/game-mode.png"),
            Self::Hide => include_bytes!("../../icons/menu/hide.png"),
            Self::Info => include_bytes!("../../icons/menu/info.png"),
            Self::Keyboard => include_bytes!("../../icons/menu/keyboard.png"),
            Self::Panel => include_bytes!("../../icons/menu/panel.png"),
            Self::Paste => include_bytes!("../../icons/menu/paste.png"),
            Self::Pin => include_bytes!("../../icons/menu/pin.png"),
            Self::Quit => include_bytes!("../../icons/menu/quit.png"),
            Self::RecentRemove => include_bytes!("../../icons/menu/recent-remove.png"),
            Self::Restart => include_bytes!("../../icons/menu/restart.png"),
            Self::Settings => include_bytes!("../../icons/menu/settings.png"),
            Self::Shield => include_bytes!("../../icons/menu/shield.png"),
            Self::Show => include_bytes!("../../icons/menu/show.png"),
            Self::Unpin => include_bytes!("../../icons/menu/unpin.png"),
        };
        let mut reader = png::Decoder::new(png).read_info().ok()?;
        let mut rgba = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut rgba).ok()?;
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return None;
        }
        rgba.truncate(info.buffer_size());
        Some(Image::new_owned(rgba, info.width, info.height))
    }
}
