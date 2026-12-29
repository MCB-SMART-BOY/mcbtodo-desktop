//! Inline vector paths use a shared 24-unit view box. GPUI tints the mask at paint time.
use gpui_kit::{Div, ParentElement as _, Styled as _, div, px, rgb};
#[derive(Clone, Copy)]
pub(crate) enum Icon {
    #[cfg(feature = "inbox")]
    Inbox,
    Info,
    Book,
    File,
    Link,
    Folder,
    CloseRail,
    OpenRail,
    CloseList,
    OpenList,
    CloseDetails,
    OpenDetails,
    Duplicate,
    Contrast,
    Settings,
    Calendar,
    List,
    Graph,
    Pin,
    More,
    Down,
    Scope,
    Chat,
    Model,
    Send,
    Plan,
    Find,
    Undo,
    Redo,
    Command,
    History,
    Pane,
    Left,
    Right,
    Close,
    Plus,
    Edit,
    Check,
    Lock,
    Multi,
    Clock,
    Bell,
    Refresh,
    Activity,
    Layers,
    #[cfg(feature = "team")]
    Run,
    #[cfg(feature = "team")]
    Progress,
    #[cfg(feature = "team")]
    Alert,
    #[cfg(feature = "team")]
    Stop,
}
pub(crate) fn icon(kind: Icon, color: u32) -> Div {
    let size = match kind {
        Icon::Close | Icon::Down => 13.,
        _ => 16.,
    };
    icon_at(kind, color, size)
}

macro_rules! path {
    ($d:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d=""#,
            $d,
            r#""/></svg>"#
        )
    };
}

pub(crate) fn icon_at(kind: Icon, color: u32, sz: f32) -> Div {
    use Icon::*;
    let data = match kind {
        #[cfg(feature = "inbox")]
        Inbox => path!("M6 4h12l4 11v5H2v-5z M2 15h6l2 3h4l2-3h6"),
        Info => path!("M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M12 7.5v.5 M11 11h1v5h1"),
        Book => path!("M6 3h14v18H6Q3 21 3 18V6Q3 3 6 3 M7 3v18 M11 8h5 M11 12h5"),
        File => path!("M5 3h9l5 5v13H5z M14 3v6h5 M8 12h8 M8 16h8"),
        Link => path!("M10 14l4-4 M7 11l-2 2a4 4 0 0 0 6 6l3-3 M17 13l2-2a4 4 0 0 0-6-6l-3 3"),
        Folder => path!("M3 6h7l2 2h9v12H3z"),
        CloseRail => path!("M4 4h16v16H4z M9 4v16 M16 9l-3 3 3 3"),
        OpenRail => path!("M4 4h16v16H4z M9 4v16 M13 9l3 3-3 3"),
        CloseList => path!("M3 6h8M3 12h6M3 18h8 M19 7l-5 5 5 5"),
        OpenList => path!("M3 6h8M3 12h6M3 18h8 M15 7l5 5-5 5"),
        CloseDetails => path!("M4 4h16v16H4z M15 4v16 M8 9l3 3-3 3"),
        OpenDetails => path!("M4 4h16v16H4z M15 4v16 M11 9l-3 3 3 3"),
        Duplicate => path!("M8 8h12v13H8z M4 16V3h12"),
        Contrast => path!(
            "M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0 M12 2v2 M12 20v2 M2 12h2 M20 12h2 M5 5l1 1 M18 18l1 1 M5 19l1-1 M18 6l1-1"
        ),
        Settings => path!("M4 6h16 M4 12h16 M4 18h16 M9 3v6 M15 9v6 M8 15v6"),
        Calendar => path!("M4 5h16v16H4z M4 10h16 M8 3v4 M16 3v4"),
        List => path!("M8 6h13M8 12h13M8 18h13 M3 6h1 M3 12h1 M3 18h1"),
        Graph => path!("M3 3h6v6H3z M15 15h6v6h-6z M3 15h6v6H3z M6 9v6 M9 6h9v9"),
        Pin => path!("M15 3l6 6-3 1-4 5v4l-9-9h4l5-4z M10 14l-7 7"),
        More => path!("M4 12h.5 M11.75 12h.5 M19.5 12h.5"),
        Down => path!("M6 9l6 6 6-6"),
        Scope | Model => path!("M3 7l9-4 9 4v10l-9 4-9-4z M3 7l9 4 9-4 M12 11v10"),
        Chat => path!("M3 4h18v13H9l-6 4z M7 9h10 M7 13h6"),
        Send => path!("M12 20V4 M5 11l7-7 7 7"),
        Plan => path!("M6 3h12v18H6z M9 8h6 M9 13l2 2 4-4"),
        Find => path!("M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0 M15 15l6 6"),
        Undo => path!("M10 5l-6 6 6 6 M4 11h11a5 5 0 0 1 5 5v3"),
        Redo => path!("M14 5l6 6-6 6 M20 11H9a5 5 0 0 0-5 5v3"),
        Command => {
            path!("M9 9V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V9")
        }
        History => path!("M4 5v5h5 M4 10a8 8 0 1 1 1 7 M12 8v4l3 2"),
        Pane => path!("M3 4h18v16H3z M15 4v16"),
        Left => path!("M15 5l-7 7 7 7"),
        Right => path!("M9 5l7 7-7 7"),
        Close => path!("M6 6l12 12 M18 6L6 18"),
        Plus => path!("M12 5v14 M5 12h14"),
        Edit => path!("M4 16L17 3l4 4L8 20l-5 1z M14 6l4 4"),
        Check => path!("M5 12l4 4L19 6"),
        Lock => path!("M5 10h14v11H5z M8 10V7a4 4 0 1 1 8 0v3 M12 14v3"),
        Multi => path!("M6 7H3v14h14v-3 M20 11v4H8V3h7 M12 7l3 3 7-7"),
        Bell => {
            path!("M6 10a6 6 0 0 1 12 0c0 5 2 5.5 2 7H4c0-1.5 2-2 2-7 M10 20a2.5 2.5 0 0 0 4 0")
        }
        Refresh => path!("M20 5v5h-5 M4 19v-5h5 M20 10a8 8 0 0 0-14-3 M4 14a8 8 0 0 0 14 3"),
        Clock => path!("M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M12 7v5l3 2"),
        Activity => path!("M2 12h5l3-8 4 16 3-8h5"),
        Layers => path!("M3 8l9-5 9 5-9 5z M3 12l9 5 9-5 M3 16l9 5 9-5"),
        #[cfg(feature = "team")]
        Run => path!("M9 6l9 6-9 6z M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0"),
        #[cfg(feature = "team")]
        Progress => path!("M20 12a8 8 0 1 1-8-8 M16 5l2 1 1 2"),
        #[cfg(feature = "team")]
        Alert => path!("M12 3 2 20h20z M12 9v5 M12 17v.2"),
        #[cfg(feature = "team")]
        Stop => path!("M5 5h14v14H5z"),
    };
    div().flex_none().size(px(sz)).child(
        gpui_kit::svg()
            .data(data.as_bytes())
            .size_full()
            .text_color(rgb(color)),
    )
}
