//! Which page is showing. Pen is home; Trainer walks through the gestures; Modes and Tuning live under Advanced.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Pen,
    Trainer,
    Advanced,
    System,
}

/// The two pages under Advanced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Advanced {
    Modes,
    Tuning,
}

impl Page {
    pub const ALL: [Page; 4] = [Page::Pen, Page::Trainer, Page::Advanced, Page::System];
    pub fn title(self) -> &'static str {
        match self {
            Page::Pen => "Pen",
            Page::Trainer => "Trainer",
            Page::Advanced => "Advanced",
            Page::System => "System",
        }
    }
}

impl Advanced {
    pub const ALL: [Advanced; 2] = [Advanced::Modes, Advanced::Tuning];
    pub fn title(self) -> &'static str {
        match self {
            Advanced::Modes => "Modes",
            Advanced::Tuning => "Tuning",
        }
    }
}

/// `FACET_PAGE`: `pen` (default), `trainer`, `advanced`, `modes`, `tuning`, `system`. The v1 names still open their page.
pub fn start(v: Option<&str>) -> (Page, Advanced) {
    match v.map(str::trim) {
        Some("advanced") | Some("modes") => (Page::Advanced, Advanced::Modes),
        Some("tuning") => (Page::Advanced, Advanced::Tuning),
        Some("system") => (Page::System, Advanced::Modes),
        Some("trainer") => (Page::Trainer, Advanced::Modes),
        _ => (Page::Pen, Advanced::Modes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pen_is_home_and_the_v1_page_names_land_under_advanced() {
        assert_eq!(start(None), (Page::Pen, Advanced::Modes));
        assert_eq!(start(Some("pen")), (Page::Pen, Advanced::Modes));
        assert_eq!(start(Some("nonsense")), (Page::Pen, Advanced::Modes));
        assert_eq!(start(Some("modes")), (Page::Advanced, Advanced::Modes));
        assert_eq!(start(Some("advanced")), (Page::Advanced, Advanced::Modes));
        assert_eq!(start(Some("tuning")), (Page::Advanced, Advanced::Tuning));
        assert_eq!(start(Some("system")).0, Page::System);
        assert_eq!(start(Some("trainer")).0, Page::Trainer);
        assert_eq!(Page::ALL.map(Page::title), ["Pen", "Trainer", "Advanced", "System"], "Trainer comes right after Pen");
        assert_eq!(Advanced::ALL.map(Advanced::title), ["Modes", "Tuning"]);
    }
}
