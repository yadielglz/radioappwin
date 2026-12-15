use std::fs;
use std::path::{Path, PathBuf};

use crate::data::default_app_data_folder;
use crate::models::{AppSettings, CartPadConfig, TransitionMode};
use crate::services::secret_protector::{protect_secret, unprotect_secret};

#[derive(Debug, Clone)]
pub struct AppSettingsService {
    settings_path: PathBuf,
}

impl AppSettingsService {
    pub fn new(custom_path: Option<PathBuf>) -> Self {
        let settings_path = match custom_path {
            Some(p) => {
                if let Some(dir) = p.parent() {
                    let _ = fs::create_dir_all(dir);
                }
                p
            }
            None => default_app_data_folder().join("settings.json"),
        };
        Self { settings_path }
    }

    pub fn settings_path(&self) -> &Path {
        &self.settings_path
    }

    pub fn load(&self) -> AppSettings {
        let bak_path = PathBuf::from(format!("{}.bak", self.settings_path.display()));
        let loaded = try_load(&self.settings_path).or_else(|| try_load(&bak_path));
        let existed = loaded.is_some();
        let mut settings = loaded.unwrap_or_default();

        hydrate_secrets(&mut settings);
        ensure_cart_pads(&mut settings);

        // One-time migration v2: AutoMix -> RadioGapless
        if existed && settings.settings_schema_version < 2
            && settings.transition_mode == TransitionMode::AutoMix
        {
            settings.transition_mode = TransitionMode::RadioGapless;
        }
        // One-time migration v3: tighten legacy 5-minute early ID tolerance to 1 minute
        if existed && settings.settings_schema_version < 3
            && settings.radio_id_minute == 0
            && settings.radio_id_tolerance_before_minutes == 5
        {
            settings.radio_id_tolerance_before_minutes = 1;
        }
        if settings.settings_schema_version < 3 {
            settings.settings_schema_version = 3;
        }

        settings
    }

    pub fn save(&self, settings: &AppSettings) -> Result<(), String> {
        let mut persisted = settings.clone();
        ensure_cart_pads(&mut persisted);

        if !persisted.stream_password.is_empty() {
            persisted.stream_password_encrypted = protect_secret(&persisted.stream_password);
            persisted.stream_password.clear();
        } else {
            persisted.stream_password_encrypted.clear();
        }

        if !persisted.git_update_token.is_empty() {
            persisted.git_update_token_encrypted = protect_secret(&persisted.git_update_token);
            persisted.git_update_token.clear();
        } else {
            persisted.git_update_token_encrypted.clear();
        }

        let json = serde_json::to_string_pretty(&persisted)
            .map_err(|e| format!("Failed serializing settings: {e}"))?;

        if let Some(parent) = self.settings_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let tmp_path = PathBuf::from(format!("{}.tmp", self.settings_path.display()));
        let bak_path = PathBuf::from(format!("{}.bak", self.settings_path.display()));

        fs::write(&tmp_path, json).map_err(|e| format!("Failed writing temp settings: {e}"))?;
        if self.settings_path.exists() {
            let _ = fs::copy(&self.settings_path, &bak_path);
        }
        fs::rename(&tmp_path, &self.settings_path)
            .map_err(|e| format!("Failed replacing settings.json: {e}"))?;
        Ok(())
    }

    pub fn export_backup(&self, settings: &AppSettings, target: &Path) -> Result<(), String> {
        let mut export_copy = settings.clone();
        export_copy.stream_password.clear();
        export_copy.stream_password_encrypted.clear();
        export_copy.git_update_token.clear();
        export_copy.git_update_token_encrypted.clear();
        let json = serde_json::to_string_pretty(&export_copy)
            .map_err(|e| format!("Failed serializing export backup: {e}"))?;
        fs::write(target, json).map_err(|e| format!("Failed writing export backup: {e}"))
    }

    pub fn import_backup(&self, source: &Path) -> Option<AppSettings> {
        let mut loaded = try_load(source)?;
        hydrate_secrets(&mut loaded);
        ensure_cart_pads(&mut loaded);
        Some(loaded)
    }
}

fn hydrate_secrets(settings: &mut AppSettings) {
    if !settings.stream_password_encrypted.is_empty() {
        let dec = unprotect_secret(&settings.stream_password_encrypted);
        if !dec.is_empty() {
            settings.stream_password = dec;
        }
    }
    if !settings.git_update_token_encrypted.is_empty() {
        let dec = unprotect_secret(&settings.git_update_token_encrypted);
        if !dec.is_empty() {
            settings.git_update_token = dec;
        }
    }
}

fn ensure_cart_pads(settings: &mut AppSettings) {
    if settings.cart_pads.len() < 8 {
        let mut defaults = CartPadConfig::create_defaults();
        for existing in &settings.cart_pads {
            if existing.slot_index < defaults.len() {
                defaults[existing.slot_index] = existing.clone();
            }
        }
        settings.cart_pads = defaults;
    }
}

fn try_load(path: &Path) -> Option<AppSettings> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}
