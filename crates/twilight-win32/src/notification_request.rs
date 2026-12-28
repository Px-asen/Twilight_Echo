#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastNotificationRequest {
    pub title: String,
    pub body: String,
    pub silent: bool,
    pub app_id: Option<String>,
}

impl ToastNotificationRequest {
    pub fn new(title: impl Into<String>, body: impl Into<String>, silent: bool) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            silent,
            app_id: None,
        }
    }
}
