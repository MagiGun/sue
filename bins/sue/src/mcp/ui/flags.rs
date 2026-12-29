//! Expose the states an applet actually publishes. Keep missing information
//! distinct from false, and never include a field value as a side effect.
use super::*;

use egui::accesskit::{Node, Toggled};

pub(super) struct Flags {
    focused: bool,
    selected: Option<bool>,
    toggled: Option<Toggled>,
    expanded: Option<bool>,
}

impl Flags {
    pub(super) fn read(node: &Node, focused: bool) -> Self {
        Self {
            focused,
            selected: node.is_selected(),
            toggled: node.toggled(),
            expanded: node.is_expanded(),
        }
    }

    pub(super) fn matches(&self, filter: Option<&str>) -> bool {
        match filter {
            None => true,
            Some("active") => self.selected == Some(true) || self.toggled == Some(Toggled::True),
            Some("inactive") => {
                self.toggled != Some(Toggled::Mixed)
                    && self.selected != Some(true)
                    && self.toggled != Some(Toggled::True)
                    && (self.selected == Some(false) || self.toggled == Some(Toggled::False))
            }
            Some("mixed") => self.toggled == Some(Toggled::Mixed),
            Some("expanded") => self.expanded == Some(true),
            Some("collapsed") => self.expanded == Some(false),
            Some("focused") => self.focused,
            Some(_) => false,
        }
    }

    pub(super) fn add_to(&self, row: &mut Json) {
        if self.focused {
            row["focused"] = true.into();
        }
        if let Some(selected) = self.selected {
            row["selected"] = selected.into();
        }
        if let Some(toggled) = self.toggled {
            row["toggled"] = match toggled {
                Toggled::True => true.into(),
                Toggled::False => false.into(),
                Toggled::Mixed => "mixed".into(),
            };
        }
        if let Some(expanded) = self.expanded {
            row["expanded"] = expanded.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_states_omit_unknown_data_and_private_contents() {
        let mut entry = Node::new(egui::Role::PasswordInput);
        entry.set_value("hidden input");
        let mut row = json!({});
        let plain = Flags::read(&entry, true);
        assert!(plain.matches(Some("focused")));
        assert!(!plain.matches(Some("inactive")));
        assert!(!plain.matches(Some("collapsed")));
        plain.add_to(&mut row);
        assert_eq!(row, json!({"focused":true}));
        let mut item = Node::new(egui::Role::CheckBox);
        item.set_toggled(Toggled::Mixed);
        item.set_expanded(false);
        item.set_selected(true);
        let mut row = json!({});
        let mixed = Flags::read(&item, false);
        assert!(mixed.matches(Some("mixed")));
        assert!(mixed.matches(Some("collapsed")));
        assert!(!mixed.matches(Some("inactive")));
        mixed.add_to(&mut row);
        assert_eq!(
            row,
            json!({"toggled":"mixed","expanded":false,"selected":true})
        );
    }

    #[test]
    fn an_agent_can_follow_the_active_page_without_a_window_image() {
        let root = super::super::super::files::Private::new().unwrap();
        let mut session = Session::boot(&root.0, true).unwrap();
        session.execute("sue_ui",&json!({"action":"viewport", "width":398,"height":863,"interface":"phone","mode":"simple"})).unwrap();
        let mut page = "Home";
        for next in ["Projects", "More", "Home", "Projects"] {
            let active = session
                .execute(
                    "sue_ui",
                    &json!({"action":"list","state":"active","query":page}),
                )
                .unwrap();
            assert_eq!(active["items"][0]["label"], page);
            let result = session
                .execute("sue_ui", &json!({"action":"list"}))
                .unwrap();
            let controls = result["items"].as_array().unwrap();
            let find = |label: &str| {
                controls
                    .iter()
                    .find(|item| item["label"] == label)
                    .unwrap_or_else(|| panic!("missing {label}"))
            };
            for label in ["Home", "Projects", "More"] {
                assert_eq!(find(label)["toggled"], label == page, "{label} on {page}");
            }
            assert!(find("Draw").get("toggled").is_none());
            let action = json!({"action":"click","control":find(next)["control"]});
            session.execute("sue_ui", &action).unwrap();
            page = next;
        }
    }
}
