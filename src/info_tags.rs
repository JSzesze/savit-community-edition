//! Workspace tag suggestions and persistent multi-selection for the Info popover.
use crate::{ApiError, Event, State, Tx, client, info::Change};
use rune::{Key, KeyEvent};

pub(crate) struct Choice {
    pub name: String,
    pub selected: bool,
    pub create: bool,
}

impl State {
    pub(crate) fn toggle_info_tags(&mut self, tx: &mut Tx) {
        if self.info.title_dirty {
            return;
        }
        self.info.tag_open = !self.info.tag_open;
        self.info.workspace_open = false;
        if self.info.tag_open {
            self.info.tag = Default::default();
            self.info.tag_active = 0;
            self.load_info_tags(tx);
            tx.focus("info-tag-search", true);
        }
        tx.instant();
    }

    pub(crate) fn load_info_tags(&mut self, tx: &mut Tx) {
        let Some(document) = self.info_document().cloned() else {
            return;
        };
        let Some(workspace) = document.workspace_id.clone() else {
            return;
        };
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        let request = self.info.begin_tag_request(!self.demo);
        tx.instant();
        if self.demo {
            return;
        }
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = client::document_tags(&session, &document.id).and_then(|result| {
                if session.user.id.as_ref() != Some(&result.user_id) {
                    return Err(ApiError::Unauthorized);
                }
                if result.workspace_id != workspace {
                    return Err(ApiError::Other(
                        "The document moved. Reopen tags to refresh.".into(),
                    ));
                }
                Ok(result.tags)
            });
            worker.send(Event::InfoTags(request, workspace, result));
        });
    }

    pub(crate) fn info_tag_choices(&self) -> Vec<Choice> {
        let Some(document) = self.info_document() else {
            return Vec::new();
        };
        let mut names = std::collections::BTreeMap::new();
        // Cached document tags keep the picker useful before its catalog arrives.
        for name in self
            .library
            .documents
            .iter()
            .filter(|d| d.workspace_id == document.workspace_id)
            .flat_map(|d| &d.tags)
            .take(500)
            .chain(
                self.info
                    .tag_catalog
                    .get(document.workspace_id.as_deref().unwrap_or_default())
                    .into_iter()
                    .flatten(),
            )
            .chain(&document.tags)
        {
            let name = name.trim();
            if !name.is_empty() {
                names.insert(name.to_lowercase(), name.to_owned());
            }
        }
        let query = self.info.tag.text.trim().to_lowercase();
        let exact = names.contains_key(&query);
        let mut choices: Vec<_> = names
            .into_iter()
            .filter(|(key, _)| query.is_empty() || key.contains(&query))
            .map(|(_, name)| Choice {
                selected: document
                    .tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(&name)),
                name,
                create: false,
            })
            .collect();
        if !query.is_empty() && !exact {
            choices.push(Choice {
                name: self.info.tag.text.trim().to_owned(),
                selected: false,
                create: true,
            });
        }
        choices
    }

    pub(crate) fn choose_info_tag(&mut self, index: usize, tx: &mut Tx) {
        if self.info.busy.is_some() || self.info.title_dirty {
            return;
        }
        let choices = self.info_tag_choices();
        let Some(choice) = choices.get(index) else {
            return;
        };
        if choice.create {
            if choice.name.chars().count() > 80 {
                self.info.error = Some("Tag names must be 80 characters or fewer.".into());
                return;
            }
            self.save_info(Change::CreateTag(choice.name.clone()), tx);
        } else {
            let Some(document) = self.info_document() else {
                return;
            };
            let mut tags: Vec<_> = document
                .tags
                .iter()
                .filter(|tag| !tag.eq_ignore_ascii_case(&choice.name))
                .cloned()
                .collect();
            if !choice.selected {
                if tags.len() >= 50 {
                    self.info.error = Some("Use up to 50 tags per document.".into());
                    return;
                }
                tags.push(choice.name.clone());
            }
            self.save_info(Change::Tags(tags), tx);
        }
    }

    pub(crate) fn info_tag_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.info.tag.preedit().is_some() || event.mods.cmd || event.mods.ctrl || event.mods.alt
        {
            return false;
        }
        let count = self.info_tag_choices().len();
        match event.key {
            Key::Down | Key::Up => {
                if count > 0 {
                    self.info.tag_active = if event.key == Key::Down {
                        (self.info.tag_active + 1) % count
                    } else {
                        (self.info.tag_active + count - 1) % count
                    };
                    tx.scroll_into_view(format!("info-tag-option-{}", self.info.tag_active));
                }
            }
            Key::Enter => {
                if !tx.key_repeat() {
                    self.choose_info_tag(self.info.tag_active, tx);
                }
            }
            _ => return false,
        }
        tx.instant();
        true
    }
}
