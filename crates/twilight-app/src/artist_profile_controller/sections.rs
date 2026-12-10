use super::*;
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Overview,
    Albums,
    Songs,
    Participation,
    Identity,
}
impl Tab {
    pub(super) fn index(self) -> usize {
        match self {
            Self::Overview => 0, Self::Albums => 1, Self::Songs => 2,
            Self::Participation => 3, Self::Identity => 4,
        }
    }
    fn has_albums(self) -> bool {
        matches!(self, Self::Overview | Self::Albums)
    }
}
pub(super) fn tab_destination(index: usize, key: &str) -> Option<usize> {
    match key {
        "right" => Some((index + 1) % 5),
        "left" => Some((index + 4) % 5),
        "home" => Some(0),
        "end" => Some(4),
        _ => None,
    }
}
#[derive(Default)]
pub(super) struct Sections {
    pub tab: Tab,
    pub page: Value,
    pub error: String,
    pub loading: bool,
    serial: u64,
}
impl Profile {
    pub fn tab(&self) -> Tab {
        self.sections.tab
    }
    pub fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.sections.tab == tab {
            return;
        }
        self.sections.tab = tab;
        self.sections.page = Value::Null;
        self.sections.error.clear();
        self.sections.serial += 1;
        self.sections.loading = false;
        if tab.has_albums() {
            self.shelf(0, cx)
        }
        cx.notify()
    }
    pub(super) fn shelf(&mut self, offset: usize, cx: &mut Context<Self>) {
        let (Some(rt), Some(q)) = (self.rt.clone(), self.query.clone()) else {
            return;
        };
        if !self.sections.tab.has_albums() {
            return;
        }
        let kind = "albums";
        self.sections.serial += 1;
        let (n, g) = (self.sections.serial, self.generation);
        self.sections.loading = true;
        self.sections.error.clear();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.artist_profile_shelf(&q, kind, offset).await
        });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |s, cx| {
                if s.sections.serial != n || s.generation != g {
                    return;
                }
                s.sections.loading = false;
                match r {
                    Ok(Ok(page)) => s.sections.page = page,
                    Ok(Err(e)) => s.sections.error = e.to_string(),
                    Err(e) => s.sections.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn artist_tabs_have_one_roving_destination_and_only_album_tabs_read_shelves() {
        for (index, tab) in [Tab::Overview, Tab::Albums, Tab::Songs, Tab::Participation, Tab::Identity].into_iter().enumerate() {
            assert_eq!(tab.index(), index);
            assert_eq!(tab.has_albums(), index < 2);
            assert_eq!(tab_destination(index, "right"), Some((index + 1) % 5));
            assert_eq!(tab_destination(index, "left"), Some((index + 4) % 5));
            assert_eq!(tab_destination(index, "home"), Some(0));
            assert_eq!(tab_destination(index, "end"), Some(4));
            assert_eq!(tab_destination(index, "enter"), None);
            assert_eq!(tab_destination(index, "tab"), None);
        }
    }
}
