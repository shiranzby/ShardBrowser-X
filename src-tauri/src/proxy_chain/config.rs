use super::{
    connector::{self, ProxyHop, ProxyKind, Target},
    credentials, detect_windows,
    error::ChainError,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

/// Missing means keep, null means clear. Only a newly entered string is sent.
#[derive(Clone, Default)]
pub enum PasswordUpdate {
    #[default]
    Keep,
    Clear,
    Replace(String),
}
impl PasswordUpdate {
    fn keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}
impl fmt::Debug for PasswordUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}
impl<'de> Deserialize<'de> for PasswordUpdate {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Option::<String>::deserialize(d)? {
            Some(s) if !s.is_empty() => Self::Replace(s),
            _ => Self::Clear,
        })
    }
}
impl Serialize for PasswordUpdate {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        // Write-only IPC input. Neither persistence nor a response may reveal it.
        s.serialize_none()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyChainSettings {
    pub enabled: bool,
    pub mode: String,
    /// Library binding resolved at each connection; credentials remain in the proxy store.
    pub selected_proxy_id: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password_saved: bool,
    #[serde(skip_serializing_if = "PasswordUpdate::keep")]
    pub password: PasswordUpdate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protected_password: Option<String>,
    #[serde(default)]
    pub hy2_sni: String,
    #[serde(default)]
    pub hy2_insecure: bool,
    #[serde(default)]
    pub hy2_obfs: String,
    #[serde(default)]
    pub hy2_obfs_password_saved: bool,
    #[serde(skip_serializing_if = "PasswordUpdate::keep")]
    pub hy2_obfs_password: PasswordUpdate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protected_hy2_obfs_password: Option<String>,
    #[serde(default)]
    pub hy2_pin_sha256: String,
    /// Preserves a malformed chain as an error instead of defaulting to direct.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub invalid: bool,
    /// Runtime-only permission derived from a profile/proxy policy. Never
    /// accepted from the global settings JSON or written back to settings.
    #[serde(skip)]
    pub(crate) allow_assigned_fallback: bool,
}
impl Default for ProxyChainSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "direct".into(),
            selected_proxy_id: None,
            host: String::new(),
            port: 0,
            username: String::new(),
            password_saved: false,
            password: PasswordUpdate::Keep,
            protected_password: None,
            hy2_sni: String::new(),
            hy2_insecure: false,
            hy2_obfs: String::new(),
            hy2_obfs_password_saved: false,
            hy2_obfs_password: PasswordUpdate::Keep,
            protected_hy2_obfs_password: None,
            hy2_pin_sha256: String::new(),
            invalid: false,
            allow_assigned_fallback: false,
        }
    }
}
impl fmt::Debug for ProxyChainSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyChainSettings")
            .field("enabled", &self.enabled)
            .field("mode", &self.mode)
            .field("invalid", &self.invalid)
            .finish_non_exhaustive()
    }
}

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ProxyChainSettings, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let mut parsed: ProxyChainSettings =
        serde_json::from_value(value.clone()).unwrap_or_else(|_| ProxyChainSettings {
            enabled: value
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            invalid: true,
            ..Default::default()
        });
    parsed.normalize_source();
    Ok(parsed)
}

impl ProxyChainSettings {
    /// The legacy automatic source now maps to the explicit Windows system
    /// source. Existing users keep their route intent while the UI can name it.
    pub(crate) fn normalize_source(&mut self) {
        if self.mode == "auto" {
            self.mode = "system".into();
            if self.host == "127.0.0.1"
                && self.port == 7890
                && self.username.is_empty()
                && !self.password_saved
                && self.protected_password.is_none()
            {
                self.host.clear();
                self.port = 0;
            }
        }
        if self.mode == "direct" && !self.invalid {
            self.enabled = false;
        }
    }

    pub fn public(&self) -> Self {
        Self {
            password_saved: self.protected_password.is_some(),
            protected_password: None,
            password: PasswordUpdate::Keep,
            hy2_obfs_password_saved: self.protected_hy2_obfs_password.is_some(),
            protected_hy2_obfs_password: None,
            hy2_obfs_password: PasswordUpdate::Keep,
            ..self.clone()
        }
    }
    pub fn apply_update(&mut self, saved: &Self) -> Result<(), ChainError> {
        self.normalize_source();
        // The client never owns stored ciphertext or password_saved.
        self.protected_password = match std::mem::take(&mut self.password) {
            PasswordUpdate::Keep => saved.protected_password.clone(),
            PasswordUpdate::Clear => None,
            PasswordUpdate::Replace(p) => Some(credentials::protect(&p)?),
        };
        self.password_saved = self.protected_password.is_some();
        self.protected_hy2_obfs_password = match std::mem::take(&mut self.hy2_obfs_password) {
            PasswordUpdate::Keep => saved.protected_hy2_obfs_password.clone(),
            PasswordUpdate::Clear => None,
            PasswordUpdate::Replace(p) => Some(credentials::protect(&p)?),
        };
        self.hy2_obfs_password_saved = self.protected_hy2_obfs_password.is_some();
        if self.enabled {
            self.validate()?;
        }
        Ok(())
    }
    fn manual_hy2_config(&self, obfs_password: String) -> Option<super::hysteria2::Hy2Config> {
        if self.mode == "hy2" {
            Some(super::hysteria2::Hy2Config {
                sni: self.hy2_sni.clone(),
                insecure: self.hy2_insecure,
                obfs: self.hy2_obfs.clone(),
                obfs_password,
                pin_sha256: self.hy2_pin_sha256.clone(),
            })
        } else {
            None
        }
    }
    pub fn validate(&self) -> Result<(), ChainError> {
        if self.invalid
            || !matches!(
                self.mode.as_str(),
                "system" | "selected" | "http" | "https" | "socks5" | "hy2"
            )
        {
            return Err(ChainError::new(
                "proxy_chain_invalid_config",
                "configuration",
                "Select the Windows system proxy, a saved proxy, or configure a manual first hop before using the proxy chain.",
            ));
        }
        if self.mode == "system" {
            return Ok(());
        }
        if self.mode == "selected" {
            self.selected_hop()?;
        } else {
            let obfs_pw = if self.hy2_obfs.trim().eq_ignore_ascii_case("salamander")
                && (self.hy2_obfs_password_saved
                    || self.protected_hy2_obfs_password.is_some()
                    || matches!(&self.hy2_obfs_password, PasswordUpdate::Replace(s) if !s.is_empty()))
            {
                match &self.hy2_obfs_password {
                    PasswordUpdate::Replace(s) => s.clone(),
                    PasswordUpdate::Clear => String::new(),
                    PasswordUpdate::Keep => "__saved__".to_owned(),
                }
            } else {
                String::new()
            };
            let hop = ProxyHop {
                kind: match self.mode.as_str() {
                    "http" => ProxyKind::Http,
                    "https" => ProxyKind::Https,
                    "hy2" => ProxyKind::Hy2,
                    _ => ProxyKind::Socks5,
                },
                host: self.host.clone(),
                port: self.port,
                username: self.username.clone(),
                password: String::new(),
                hy2: self.manual_hy2_config(obfs_pw),
            };
            connector::validate(&hop, &Target::new("example.com", 443)?)?;
        }
        Ok(())
    }
    fn selected_hop(&self) -> Result<ProxyHop, ChainError> {
        let missing = || {
            ChainError::new(
                "proxy_chain_invalid_config",
                "configuration",
                "Select an existing first-layer proxy in this space before connecting.",
            )
        };
        let id = self
            .selected_proxy_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(missing)?;
        let entry = crate::space::proxy::get(id)
            .map_err(|_| missing())?
            .ok_or_else(missing)?;
        ProxyHop::from_entry(&entry)
    }
    pub fn hop(&self, saved: &Self) -> Result<ProxyHop, ChainError> {
        self.validate()?;
        if self.mode == "system" {
            return Err(ChainError::new(
                "proxy_chain_system_target_required",
                "configuration",
                "The Windows system proxy must be resolved for the destination.",
            ));
        }
        if self.mode == "selected" {
            return self.selected_hop();
        }
        let password = match &self.password {
            PasswordUpdate::Replace(p) => p.clone(),
            PasswordUpdate::Clear => String::new(),
            PasswordUpdate::Keep => saved
                .protected_password
                .as_deref()
                .map(credentials::unprotect)
                .transpose()?
                .unwrap_or_default(),
        };
        let obfs_password = match &self.hy2_obfs_password {
            PasswordUpdate::Replace(p) => p.clone(),
            PasswordUpdate::Clear => String::new(),
            PasswordUpdate::Keep => saved
                .protected_hy2_obfs_password
                .as_deref()
                .map(credentials::unprotect)
                .transpose()?
                .unwrap_or_default(),
        };
        let hop = ProxyHop {
            kind: match self.mode.as_str() {
                "http" => ProxyKind::Http,
                "https" => ProxyKind::Https,
                "hy2" => ProxyKind::Hy2,
                _ => ProxyKind::Socks5,
            },
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            password,
            hy2: self.manual_hy2_config(obfs_password),
        };
        connector::validate(&hop, &Target::new("example.com", 443)?)?;
        Ok(hop)
    }

    pub async fn resolve_for(
        &self,
        saved: &Self,
        target: &Target,
    ) -> Result<detect_windows::ResolvedProxy, ChainError> {
        self.validate()?;
        if self.mode == "system" {
            return detect_windows::resolve_for(target).await;
        }
        Ok(detect_windows::ResolvedProxy::manual(self.hop(saved)?))
    }

    pub async fn hop_for(&self, saved: &Self, target: &Target) -> Result<ProxyHop, ChainError> {
        self.resolve_for(saved, target)
            .await
            .map(|resolved| resolved.hop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Deserialize)]
    struct Old {
        #[serde(default, deserialize_with = "deserialize")]
        proxy_chain: ProxyChainSettings,
    }
    #[test]
    fn global_selected_proxy_requires_a_binding_and_https_stays_tls() {
        let missing = ProxyChainSettings {
            enabled: true,
            mode: "selected".into(),
            ..Default::default()
        };
        assert_eq!(
            missing.validate().unwrap_err().code,
            "proxy_chain_invalid_config"
        );
        let manual = ProxyChainSettings {
            enabled: true,
            mode: "https".into(),
            host: "proxy.example".into(),
            port: 443,
            ..Default::default()
        };
        assert!(matches!(
            manual.hop(&manual).unwrap().kind,
            ProxyKind::Https
        ));
        let old: ProxyChainSettings = serde_json::from_str(
            r#"{"enabled":true,"mode":"http","host":"127.0.0.1","port":7890}"#,
        )
        .unwrap();
        assert!(old.selected_proxy_id.is_none());
        assert!(matches!(old.hop(&old).unwrap().kind, ProxyKind::Http));
    }

    #[test]
    fn fallback_permission_cannot_be_injected_through_settings_json() {
        let config: ProxyChainSettings = serde_json::from_str(r#"{"enabled":true,"mode":"http","host":"127.0.0.1","port":7890,"allow_assigned_fallback":true}"#).unwrap();
        assert!(!config.allow_assigned_fallback);
        let mut runtime = config.clone();
        runtime.allow_assigned_fallback = true;
        assert!(serde_json::to_value(runtime)
            .unwrap()
            .get("allow_assigned_fallback")
            .is_none());
    }

    #[test]
    fn old_settings_default_off_but_malformed_enabled_stays_closed() {
        assert!(
            !serde_json::from_str::<Old>("{}")
                .unwrap()
                .proxy_chain
                .enabled
        );
        let s = serde_json::from_str::<Old>(r#"{"proxy_chain":{"enabled":true,"port":"bad"}}"#)
            .unwrap();
        assert!(s.proxy_chain.enabled && s.proxy_chain.validate().is_err());
        assert!(
            serde_json::from_str::<Old>(r#"{"proxy_chain":null}"#)
                .unwrap()
                .proxy_chain
                .enabled
        );
    }

    #[test]
    fn enabled_legacy_auto_becomes_system_and_requires_target_resolution() {
        let mut migrated = serde_json::from_str::<Old>(
            r#"{"proxy_chain":{"enabled":true,"mode":"auto","host":"127.0.0.1","port":7890}}"#,
        )
        .unwrap()
        .proxy_chain;
        assert!(migrated.enabled);
        assert_eq!(migrated.mode, "system");
        assert!(migrated.host.is_empty());
        assert_eq!(migrated.port, 0);
        assert!(migrated.hop(&migrated).is_err());

        migrated.enabled = true;
        migrated.apply_update(&Default::default()).unwrap();
        assert!(migrated.enabled);
        assert_eq!(serde_json::to_value(migrated).unwrap()["mode"], "system");
    }

    #[test]
    fn missing_and_null_password_are_distinct_and_public_is_redacted() {
        let a: ProxyChainSettings = serde_json::from_str("{}").unwrap();
        let b: ProxyChainSettings = serde_json::from_str(r#"{"password":null}"#).unwrap();
        assert!(matches!(a.password, PasswordUpdate::Keep));
        assert!(matches!(b.password, PasswordUpdate::Clear));
        let s = ProxyChainSettings {
            password: PasswordUpdate::Replace("synthetic-secret".into()),
            protected_password: Some("synthetic-cipher".into()),
            ..a
        };
        let public = serde_json::to_string(&s.public()).unwrap();
        assert!(!public.contains("synthetic"));
        assert!(!format!("{s:?}").contains("synthetic"));
    }
}
