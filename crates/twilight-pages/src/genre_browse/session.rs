pub(super) type Session = crate::view_session::ViewSession;
impl Session {
    pub(super) fn new() -> Result<Self, String> {
        Self::with(
            include_str!("../../assets/genre-view.js"),
            "genreAction",
            "genreFrame",
        )
    }
}
