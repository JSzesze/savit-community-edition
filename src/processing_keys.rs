use crate::{Event, State, Tx};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

use crate::profile::PROCESSING_KEY_SERVICE;
const ITEM_NOT_FOUND: i32 = -25300;

pub(crate) struct KeySettings {
    pub draft: rune::TextEdit,
    pub present: Option<bool>,
    pub busy: bool,
    pub error: Option<String>,
}

impl Default for KeySettings {
    fn default() -> Self {
        Self {
            draft: rune::TextEdit::default().secure(),
            present: None,
            busy: false,
            error: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ProcessingKey {
    Supadata,
    Mistral,
    Soniox,
    MistralInsights,
}

impl ProcessingKey {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Supadata => "Supadata",
            Self::Mistral => "Mistral",
            Self::Soniox => "Soniox",
            Self::MistralInsights => "Mistral",
        }
    }

    fn account(self) -> &'static str {
        match self {
            Self::MistralInsights => "Mistral Meeting Insights",
            _ => self.name(),
        }
    }

    pub(crate) fn read(self) -> Result<Option<Vec<u8>>, String> {
        match get_generic_password(PROCESSING_KEY_SERVICE, self.account()) {
            Ok(key) => Ok(Some(key)),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(_) => Err(format!(
                "Savit couldn’t read the {} key from Keychain.",
                self.name()
            )),
        }
    }
}

impl State {
    pub(crate) fn processing_key(&self, provider: ProcessingKey) -> &KeySettings {
        match provider {
            ProcessingKey::Supadata => &self.local_links.key,
            ProcessingKey::Mistral => &self.files.key,
            ProcessingKey::Soniox => &self.meeting_processing.soniox_key,
            ProcessingKey::MistralInsights => &self.meeting_processing.mistral_key,
        }
    }

    pub(crate) fn processing_key_mut(&mut self, provider: ProcessingKey) -> &mut KeySettings {
        match provider {
            ProcessingKey::Supadata => &mut self.local_links.key,
            ProcessingKey::Mistral => &mut self.files.key,
            ProcessingKey::Soniox => &mut self.meeting_processing.soniox_key,
            ProcessingKey::MistralInsights => &mut self.meeting_processing.mistral_key,
        }
    }

    pub(crate) fn poll_processing_key(&mut self, provider: ProcessingKey) -> bool {
        let key = self.processing_key(provider);
        if self.demo
            || !self.is_local_library()
            || self.page != crate::state::Page::Settings
            || key.present.is_some()
            || key.busy
            || key.error.is_some()
        {
            return false;
        }
        self.processing_key_mut(provider).busy = true;
        let worker = self.worker();
        std::thread::spawn(move || {
            worker.send(Event::ProcessingKey(
                provider,
                provider.read().map(|key| key.is_some()),
            ));
        });
        true
    }

    pub(crate) fn save_processing_key(&mut self, provider: ProcessingKey, tx: &mut Tx) {
        let settings = self.processing_key_mut(provider);
        if settings.busy {
            return;
        }
        let key = settings.draft.text.trim();
        if key.is_empty() || key.len() > 512 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            settings.error = Some(format!("Enter a valid {} API key.", provider.name()));
            tx.instant();
            return;
        }
        let key = key.as_bytes().to_vec();
        settings.draft = rune::TextEdit::default().secure();
        settings.busy = true;
        settings.error = None;
        let worker = self.worker();
        std::thread::spawn(move || {
            worker.send(Event::ProcessingKey(
                provider,
                set_generic_password(PROCESSING_KEY_SERVICE, provider.account(), &key)
                    .map(|_| true)
                    .map_err(|_| "Savit couldn’t save the key to Keychain.".into()),
            ));
        });
        tx.instant();
    }

    pub(crate) fn remove_processing_key(&mut self, provider: ProcessingKey, tx: &mut Tx) {
        let settings = self.processing_key_mut(provider);
        if settings.busy {
            return;
        }
        settings.busy = true;
        settings.error = None;
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = match delete_generic_password(PROCESSING_KEY_SERVICE, provider.account()) {
                Ok(()) => Ok(false),
                Err(error) if error.code() == ITEM_NOT_FOUND => Ok(false),
                Err(_) => Err("Savit couldn’t remove the key from Keychain.".into()),
            };
            worker.send(Event::ProcessingKey(provider, result));
        });
        tx.instant();
    }

    pub(crate) fn processing_key_finished(
        &mut self,
        provider: ProcessingKey,
        result: Result<bool, String>,
        tx: &mut Tx,
    ) {
        let key = self.processing_key_mut(provider);
        key.busy = false;
        match result {
            Ok(present) => {
                key.present = Some(present);
                key.error = None;
            }
            Err(error) => key.error = Some(error),
        }
        tx.instant();
    }
}
