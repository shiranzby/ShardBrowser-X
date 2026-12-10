//! Provider configuration is local to this Windows account. DPAPI protects
//! credentials and extraction links. View responses include their saved state.
use crate::{
    proxy_chain::credentials,
    space::proxy::{ProxyCapabilities, ProxyEntry, ProxyKind},
    store,
};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    sync::Mutex,
};
static WRITE: Mutex<()> = Mutex::new(());
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Credential {
    pub username: String,
    pub password: String,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ConnectionMethod {
    Account,
    Api,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    #[serde(default)]
    name: String,
    #[serde(default)]
    folder: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    city: String,
    #[serde(default = "default_use_system_proxy")]
    use_system_proxy: bool,
    #[serde(default)]
    extract_route: Option<crate::tnbproxy::Route>,
    #[serde(default)]
    extract_first_hop_proxy_id: String,
    connection_method: Option<ConnectionMethod>,
    early_rotation: bool,
    #[serde(default = "default_session_type")]
    session_type: String,
    #[serde(default = "default_session_minutes")]
    session_minutes: u32,
    #[serde(default = "default_generation_count")]
    generation_count: u32,
    relay: String,
    #[serde(default = "default_relay_kind")]
    relay_kind: String,
    relay_extract_url: Option<String>,
    username_template: String,
    tnb_server: String,
    tnb_relay: String,
    tnb_plan: String,
    tnb_kind: String,
    account: Option<String>,
    tnb_api: Option<String>,
    tnb_api_origin: Option<String>,
    tnb_proxy: Option<String>,
    custom_name: String,
    custom_server: String,
    #[serde(
        rename = "custom_extract_url",
        skip_serializing_if = "String::is_empty"
    )]
    legacy_custom_extract_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_extract_url_dpapi: Option<String>,
    custom_plan: String,
    custom_kind: String,
    custom_website: String,
    custom_whitelist: String,
    custom_api: Option<String>,
    custom_proxy: Option<String>,
}
#[derive(Default, Serialize, Deserialize)]
struct ProviderFile {
    #[serde(flatten)]
    defaults: Stored,
    /// Full TNB defaults. Older files only had the flat 1024Proxy defaults
    /// plus `tnb_generation`, so reads and the first 1024Proxy save migrate
    /// that legacy representation into this independent slot.
    #[serde(default)]
    tnb_defaults: Option<Stored>,
    #[serde(default)]
    custom_providers: BTreeMap<uuid::Uuid, Stored>,
    #[serde(default)]
    tnb_generation: Option<GenerationDefaults>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy_custom_generation: Option<GenerationDefaults>,
}

#[derive(Serialize, Deserialize)]
struct GenerationDefaults {
    #[serde(default = "default_tnb_name")]
    name: String,
    folder: String,
    country: String,
    state: String,
    city: String,
    #[serde(default = "default_use_system_proxy")]
    pub use_system_proxy: bool,
    #[serde(default)]
    extract_route: Option<crate::tnbproxy::Route>,
    #[serde(default)]
    extract_first_hop_proxy_id: String,
    #[serde(default)]
    connection_method: Option<ConnectionMethod>,
    #[serde(default)]
    early_rotation: bool,
    session_type: String,
    session_minutes: u32,
    generation_count: u32,
}

impl GenerationDefaults {
    fn from_stored(value: &Stored) -> Self {
        Self {
            name: value.name.clone(),
            folder: value.folder.clone(),
            country: value.country.clone(),
            state: value.state.clone(),
            city: value.city.clone(),
            use_system_proxy: value.use_system_proxy,
            extract_route: value.extract_route,
            extract_first_hop_proxy_id: value.extract_first_hop_proxy_id.clone(),
            connection_method: value.connection_method,
            early_rotation: value.early_rotation,
            session_type: value.session_type.clone(),
            session_minutes: value.session_minutes,
            generation_count: value.generation_count,
        }
    }

    fn apply(&self, value: &mut Stored) {
        value.name.clone_from(&self.name);
        value.folder.clone_from(&self.folder);
        value.country.clone_from(&self.country);
        value.state.clone_from(&self.state);
        value.city.clone_from(&self.city);
        value.use_system_proxy = self.use_system_proxy;
        value.extract_route = self.extract_route;
        value
            .extract_first_hop_proxy_id
            .clone_from(&self.extract_first_hop_proxy_id);
        value.connection_method = self.connection_method;
        value.early_rotation = self.early_rotation;
        value.session_type.clone_from(&self.session_type);
        value.session_minutes = self.session_minutes;
        value.generation_count = self.generation_count;
    }
}

#[derive(Serialize)]
pub struct CustomProviderSummary {
    id: uuid::Uuid,
    name: String,
}
fn default_tnb_name() -> String {
    "TNBProxy".into()
}
fn default_session_type() -> String {
    "sticky".into()
}
fn default_session_minutes() -> u32 {
    180
}
fn default_generation_count() -> u32 {
    10
}
fn default_use_system_proxy() -> bool {
    true
}
fn default_relay_kind() -> String {
    "socks5".into()
}
const TNB_API_SERVER: &str = "http://hkdata.adv.tnbproxy.com:9090";
const TNB_GATEWAY: &str = "hkdata.adv.tnbproxy.com:4104";
fn custom_provider_name(value: &Stored) -> &str {
    let name = value.name.trim();
    if name.is_empty() {
        value.custom_name.trim()
    } else {
        name
    }
}
fn normalize_custom_provider(value: &mut Stored) {
    let name = custom_provider_name(value).to_owned();
    value.name = name.clone();
    value.custom_name = name;
}
impl Default for Stored {
    fn default() -> Self {
        Self {
            name: "1024Proxy".into(),
            folder: String::new(),
            country: String::new(),
            state: String::new(),
            city: String::new(),
            use_system_proxy: default_use_system_proxy(),
            extract_route: None,
            extract_first_hop_proxy_id: String::new(),
            connection_method: None,
            early_rotation: false,
            session_type: default_session_type(),
            session_minutes: default_session_minutes(),
            generation_count: default_generation_count(),
            relay: "us.1024proxy.io:3000".into(),
            relay_kind: "socks5".into(),
            relay_extract_url: None,
            username_template: "{username}{location}".into(),
            tnb_server: TNB_API_SERVER.into(),
            tnb_relay: TNB_GATEWAY.into(),
            tnb_plan: "advanced_traffic".into(),
            tnb_kind: "socks5".into(),
            account: None,
            tnb_api: None,
            tnb_api_origin: None,
            tnb_proxy: None,
            custom_name: "Custom provider".into(),
            custom_server: String::new(),
            legacy_custom_extract_url: String::new(),
            custom_extract_url_dpapi: None,
            custom_plan: String::new(),
            custom_kind: "socks5".into(),
            custom_website: String::new(),
            custom_whitelist: String::new(),
            custom_api: None,
            custom_proxy: None,
        }
    }
}
impl Stored {
    fn effective_extract_route(&self) -> crate::tnbproxy::Route {
        self.extract_route.unwrap_or(if self.use_system_proxy {
            crate::tnbproxy::Route::System
        } else {
            crate::tnbproxy::Route::Direct
        })
    }

    fn discard_custom_extract_link(&mut self) {
        self.legacy_custom_extract_url.clear();
        self.custom_extract_url_dpapi = None;
    }

    fn custom_extract_link(&self) -> std::result::Result<String, &'static str> {
        if let Some(sealed) = self.custom_extract_url_dpapi.as_deref() {
            open_extract_link(sealed)
        } else {
            Ok(self.legacy_custom_extract_url.clone())
        }
    }
}

#[derive(Serialize)]
pub struct ProviderView {
    pub custom_providers: Vec<CustomProviderSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable_credentials: Vec<&'static str>,
    pub name: String,
    pub folder: String,
    pub country: String,
    pub state: String,
    pub city: String,
    pub use_system_proxy: bool,
    pub extract_route: crate::tnbproxy::Route,
    pub extract_first_hop_proxy_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    connection_method: Option<ConnectionMethod>,
    pub early_rotation: bool,
    pub session_type: String,
    pub session_minutes: u32,
    pub generation_count: u32,
    pub relay: String,
    pub relay_kind: String,
    pub relay_extract_url_saved: bool,
    pub username: String,
    pub username_template: String,
    pub password_saved: bool,
    pub tnb_server: String,
    pub tnb_relay: String,
    pub tnb_plan: String,
    pub tnb_kind: String,
    pub tnb_api_username: String,
    pub tnb_api_password_saved: bool,
    pub tnb_proxy_username: String,
    pub tnb_proxy_password_saved: bool,
    pub custom_name: String,
    pub custom_server: String,
    pub custom_extract_url_saved: bool,
    pub custom_plan: String,
    pub custom_kind: String,
    pub custom_website: String,
    pub custom_whitelist: String,
    pub custom_api_username: String,
    pub custom_api_password_saved: bool,
    pub custom_proxy_username: String,
    pub custom_proxy_password_saved: bool,
}
#[derive(Deserialize)]
pub struct ProviderUpdate {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub city: String,
    #[serde(default = "default_use_system_proxy")]
    pub use_system_proxy: bool,
    #[serde(default)]
    pub extract_route: Option<crate::tnbproxy::Route>,
    #[serde(default)]
    pub extract_first_hop_proxy_id: String,
    connection_method: Option<ConnectionMethod>,
    early_rotation: Option<bool>,
    #[serde(default = "default_session_type")]
    pub session_type: String,
    #[serde(default = "default_session_minutes")]
    pub session_minutes: u32,
    #[serde(default = "default_generation_count")]
    pub generation_count: u32,
    pub relay: String,
    pub relay_kind: Option<String>,
    relay_extract_url: Option<String>,
    pub username: String,
    pub username_template: String,
    pub password: Option<String>,
    pub tnb_server: String,
    pub tnb_relay: Option<String>,
    pub tnb_plan: String,
    pub tnb_kind: String,
    #[serde(default)]
    pub tnb_api_username: String,
    pub tnb_api_password: Option<String>,
    #[serde(default)]
    pub tnb_proxy_username: String,
    pub tnb_proxy_password: Option<String>,
    #[serde(default)]
    pub custom_name: String,
    #[serde(default)]
    pub custom_server: String,
    pub custom_extract_url: Option<String>,
    #[serde(default)]
    pub custom_plan: String,
    #[serde(default)]
    pub custom_kind: String,
    #[serde(default)]
    pub custom_website: String,
    #[serde(default)]
    pub custom_whitelist: String,
    #[serde(default)]
    pub custom_api_username: String,
    pub custom_api_password: Option<String>,
    #[serde(default)]
    pub custom_proxy_username: String,
    pub custom_proxy_password: Option<String>,
}
fn path() -> Result<std::path::PathBuf> {
    Ok(store::config_root()?.join("proxy-provider-defaults.json"))
}
fn load_file() -> Result<ProviderFile> {
    let path = path()?;
    if !path.exists() {
        return Ok(ProviderFile::default());
    }
    let mut file: ProviderFile = serde_json::from_slice(&fs::read(path)?)
        .map_err(|_| anyhow!("provider_defaults_unreadable"))?;
    for provider in file.custom_providers.values_mut() {
        normalize_custom_provider(provider);
    }
    Ok(file)
}
fn load() -> Result<Stored> {
    Ok(load_file()?.defaults)
}

fn legacy_tnb_stored(file: &ProviderFile) -> Stored {
    let mut value = file.defaults.clone();
    value.connection_method = None;
    value.early_rotation = false;
    value.relay_extract_url = None;
    value.discard_custom_extract_link();
    if let Some(generation) = file.tnb_generation.as_ref() {
        generation.apply(&mut value);
    } else {
        value.name = default_tnb_name();
    }
    set_tnb_endpoint_defaults(&mut value);
    value
}

fn tnb_stored(file: &ProviderFile) -> Stored {
    let Some(mut value) = file.tnb_defaults.clone() else {
        return legacy_tnb_stored(file);
    };
    value.discard_custom_extract_link();
    if let Some(generation) = file.tnb_generation.as_ref() {
        generation.apply(&mut value);
    }
    set_tnb_endpoint_defaults(&mut value);
    value
}

fn set_tnb_endpoint_defaults(value: &mut Stored) {
    if value.tnb_server.trim().is_empty() {
        value.tnb_server = TNB_API_SERVER.into();
    }
    if value.tnb_relay.trim().is_empty() {
        value.tnb_relay = TNB_GATEWAY.into();
    }
}

impl ProviderFile {
    fn legacy_custom_stored(&self) -> Stored {
        let mut value = self.defaults.clone();
        value.connection_method = None;
        value.early_rotation = false;
        value.relay_extract_url = None;
        if let Some(generation) = &self.legacy_custom_generation {
            generation.apply(&mut value);
        }
        value.name.clone_from(&value.custom_name);
        value
    }

    fn summaries(&self) -> Vec<CustomProviderSummary> {
        self.custom_providers
            .iter()
            .map(|(&id, provider)| CustomProviderSummary {
                id,
                name: custom_provider_name(provider).to_owned(),
            })
            .collect()
    }

    #[cfg(windows)]
    fn protect_legacy_extract_links(&mut self) -> Result<()> {
        if let Some(tnb) = &mut self.tnb_defaults {
            tnb.discard_custom_extract_link();
        }
        for provider in
            std::iter::once(&mut self.defaults).chain(self.custom_providers.values_mut())
        {
            if provider.custom_extract_url_dpapi.is_none() {
                provider.custom_extract_url_dpapi =
                    seal_extract_link(&provider.legacy_custom_extract_url)?;
            }
            provider.legacy_custom_extract_url.clear();
        }
        Ok(())
    }
}
fn decode(raw: Option<&str>) -> Result<Credential> {
    match raw {
        None => Ok(Credential::default()),
        Some(raw) => {
            let text = credentials::unprotect(raw)
                .map_err(|_| anyhow!("provider_credentials_unavailable"))?;
            serde_json::from_str(&text).map_err(|_| anyhow!("provider_credentials_unavailable"))
        }
    }
}
fn view(v: Stored) -> ProviderView {
    let mut unavailable_credentials = Vec::new();
    let mut read = |field, stored: Option<&str>| match decode(stored) {
        Ok(value) => (value.username, !value.password.is_empty()),
        Err(_) => {
            unavailable_credentials.push(field);
            // A sealed value remains present, including for explicit clear
            // and the TNB authentication switches.
            (String::new(), true)
        }
    };
    let (username, password_saved) = read("password", v.account.as_deref());
    let (tnb_api_username, tnb_api_password_saved) = read("tnb_api_password", v.tnb_api.as_deref());
    let (tnb_proxy_username, tnb_proxy_password_saved) =
        read("tnb_proxy_password", v.tnb_proxy.as_deref());
    let (custom_api_username, custom_api_password_saved) =
        read("custom_api_password", v.custom_api.as_deref());
    let (custom_proxy_username, custom_proxy_password_saved) =
        read("custom_proxy_password", v.custom_proxy.as_deref());
    if v.relay_extract_url
        .as_deref()
        .is_some_and(|sealed| open_extract_link(sealed).is_err())
    {
        unavailable_credentials.push("relay_extract_url");
    }
    if v.custom_extract_url_dpapi.is_some() && v.custom_extract_link().is_err() {
        unavailable_credentials.push("custom_extract_url");
    }
    let custom_extract_url_saved =
        v.custom_extract_url_dpapi.is_some() || !v.legacy_custom_extract_url.trim().is_empty();
    let extract_route = v.effective_extract_route();
    ProviderView {
        custom_providers: Vec::new(),
        unavailable_credentials,
        name: v.name,
        folder: v.folder,
        country: v.country,
        state: v.state,
        city: v.city,
        use_system_proxy: v.use_system_proxy,
        extract_route,
        extract_first_hop_proxy_id: v.extract_first_hop_proxy_id,
        connection_method: v.connection_method,
        early_rotation: v.early_rotation,
        session_type: v.session_type,
        session_minutes: v.session_minutes,
        generation_count: v.generation_count,
        relay: v.relay,
        relay_kind: v.relay_kind,
        relay_extract_url_saved: v.relay_extract_url.is_some(),
        username,
        username_template: v.username_template,
        password_saved,
        tnb_server: v.tnb_server,
        tnb_relay: v.tnb_relay,
        tnb_plan: v.tnb_plan,
        tnb_kind: v.tnb_kind,
        tnb_api_username,
        tnb_api_password_saved,
        tnb_proxy_username,
        tnb_proxy_password_saved,
        custom_name: v.custom_name,
        custom_server: v.custom_server,
        custom_extract_url_saved,
        custom_plan: v.custom_plan,
        custom_kind: v.custom_kind,
        custom_website: v.custom_website,
        custom_whitelist: v.custom_whitelist,
        custom_api_username,
        custom_api_password_saved,
        custom_proxy_username,
        custom_proxy_password_saved,
    }
}
pub fn get() -> Result<ProviderView> {
    get_for(None, false, false)
}

pub fn get_legacy_custom() -> Result<ProviderView> {
    let file = load_file()?;
    let mut result = view(file.legacy_custom_stored());
    result.custom_providers = file.summaries();
    Ok(result)
}

pub fn get_for(id: Option<uuid::Uuid>, create: bool, tnb: bool) -> Result<ProviderView> {
    let mut file = load_file()?;
    let summaries = file.summaries();
    let mut value = match id {
        Some(_) if create => Stored::default(),
        Some(id) => file
            .custom_providers
            .remove(&id)
            .ok_or_else(|| anyhow!("provider_not_found"))?,
        None if tnb => tnb_stored(&file),
        None => file.defaults.clone(),
    };
    if id.is_some() {
        if create {
            value.name.clear();
            value.custom_name.clear();
        } else {
            normalize_custom_provider(&mut value);
        }
    }
    if !tnb && id.is_none() {
        // The built-in 1024Proxy route supports sticky sessions up to 120
        // minutes. Keep the displayed and saved default aligned with the
        // value used by generation, including legacy files that used 180.
        value.session_minutes = value.session_minutes.clamp(1, 120);
        if value.session_type == "rotating" {
            value.session_type = "per_request".into();
        }
    }
    let mut result = view(value);
    result.custom_providers = summaries;
    Ok(result)
}
fn valid_text(raw: &str, max: usize) -> bool {
    raw.len() <= max && !raw.chars().any(char::is_control)
}
fn relay(raw: &str) -> Result<(String, u16)> {
    let u = url::Url::parse(&format!("socks5://{}", raw.trim()))
        .map_err(|_| anyhow!("provider_invalid_relay"))?;
    if !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || !matches!(u.path(), "" | "/")
    {
        return Err(anyhow!("provider_invalid_relay"));
    }
    Ok((
        u.host_str()
            .ok_or_else(|| anyhow!("provider_invalid_relay"))?
            .to_owned(),
        u.port().ok_or_else(|| anyhow!("provider_invalid_relay"))?,
    ))
}
fn seal(username: String, password: Option<String>, old: Option<&str>) -> Result<Option<String>> {
    if !valid_text(&username, 1024) {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    let password = match password {
        Some(p) => p,
        None => match decode(old) {
            Ok(value) => value.password,
            Err(_) if username.is_empty() => return Ok(old.map(str::to_owned)),
            Err(error) => return Err(error),
        },
    };
    if !valid_text(&password, 4096) {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    if username.is_empty() && password.is_empty() {
        return Ok(None);
    }
    let text = serde_json::to_string(&Credential { username, password })?;
    Ok(Some(credentials::protect(&text).map_err(|_| {
        anyhow!("provider_credentials_unavailable")
    })?))
}

fn seal_1024_link(raw: &str) -> Result<Option<String>> {
    if !raw.trim().is_empty() {
        crate::tnbproxy::extract_1024_url(raw).map_err(|error| anyhow!("{error}"))?;
    }
    seal_extract_link(raw)
}

fn seal_extract_link(raw: &str) -> Result<Option<String>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let sealed =
        credentials::protect(raw).map_err(|_| anyhow!("provider_credentials_unavailable"))?;
    Ok(Some(sealed))
}

fn open_extract_link(sealed: &str) -> std::result::Result<String, &'static str> {
    credentials::unprotect(sealed).map_err(|_| "provider_credentials_unavailable")
}

pub(crate) fn saved_1024_extract_link() -> std::result::Result<String, &'static str> {
    let defaults = load().map_err(|_| "provider_defaults_unreadable")?;
    let sealed = defaults
        .relay_extract_url
        .as_deref()
        .ok_or("provider_invalid_extract_url")?;
    open_extract_link(sealed)
}
pub fn save(v: ProviderUpdate) -> Result<ProviderView> {
    save_for(None, false, false, v)
}

pub fn save_for(
    id: Option<uuid::Uuid>,
    create: bool,
    tnb: bool,
    v: ProviderUpdate,
) -> Result<ProviderView> {
    save_defaults(id, create, tnb, false, v)
}

pub fn save_legacy_custom(v: ProviderUpdate) -> Result<ProviderView> {
    save_defaults(None, false, false, true, v)
}

fn save_defaults(
    id: Option<uuid::Uuid>,
    create: bool,
    tnb: bool,
    legacy_custom: bool,
    mut v: ProviderUpdate,
) -> Result<ProviderView> {
    let _guard = WRITE
        .lock()
        .map_err(|_| anyhow!("provider_defaults_busy"))?;
    if !matches!(
        v.session_type.as_str(),
        "sticky" | "rotating" | "per_request"
    ) || !(1..=1440).contains(&v.session_minutes)
        || !(1..=1000).contains(&v.generation_count)
    {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    for text in [
        &v.folder,
        &v.country,
        &v.state,
        &v.city,
        &v.extract_first_hop_proxy_id,
    ] {
        if !valid_text(text, 256) {
            return Err(anyhow!("provider_defaults_invalid"));
        }
    }
    if !legacy_custom && !valid_text(&v.name, 256) {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    if !legacy_custom {
        validate_built_in_update(&v)?;
    }
    if tnb {
        if let Some(gateway) = v
            .tnb_relay
            .as_deref()
            .filter(|gateway| !gateway.trim().is_empty())
        {
            relay(gateway)?;
        }
    }
    let update_custom = id.is_some() || legacy_custom;
    let custom_provider_name = if id.is_some() {
        if v.name.trim().is_empty() {
            v.custom_name.trim().to_owned()
        } else {
            v.name.trim().to_owned()
        }
    } else {
        String::new()
    };
    if id.is_some() && custom_provider_name.is_empty() {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    if id.is_some()
        && create
        && v.custom_server.trim().is_empty()
        && v.custom_extract_url
            .as_deref()
            .unwrap_or_default()
            .trim()
            .is_empty()
    {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    if !tnb && id.is_none() && !legacy_custom {
        v.session_minutes = v.session_minutes.clamp(1, 120);
        if v.session_type == "rotating" {
            v.session_type = "per_request".into();
        }
    }
    let mut file = load_file()?;
    let empty = Stored::default();
    let old = match id {
        Some(id) if create => {
            if file.custom_providers.contains_key(&id) {
                return Err(anyhow!("provider_defaults_invalid"));
            }
            empty.clone()
        }
        Some(id) => file
            .custom_providers
            .get(&id)
            .ok_or_else(|| anyhow!("provider_not_found"))?
            .clone(),
        None if tnb => tnb_stored(&file),
        None if legacy_custom => file.legacy_custom_stored(),
        None => file.defaults.clone(),
    };
    if update_custom {
        validate_custom_update(&v, &old.custom_server, &old.custom_kind)?;
    }
    let effective_route = v.extract_route.unwrap_or(if v.use_system_proxy {
        crate::tnbproxy::Route::System
    } else {
        crate::tnbproxy::Route::Direct
    });
    let mut saved = Stored {
        name: if id.is_some() {
            custom_provider_name.clone()
        } else if v.name.trim().is_empty() {
            old.name.clone()
        } else {
            v.name.trim().into()
        },
        folder: v.folder.trim().into(),
        country: v.country.trim().to_uppercase(),
        state: v.state.trim().into(),
        city: v.city.trim().into(),
        use_system_proxy: matches!(effective_route, crate::tnbproxy::Route::System),
        extract_route: Some(effective_route),
        extract_first_hop_proxy_id: v.extract_first_hop_proxy_id.trim().into(),
        connection_method: v.connection_method.or(old.connection_method),
        early_rotation: v.early_rotation.unwrap_or(old.early_rotation),
        session_type: v.session_type,
        session_minutes: v.session_minutes,
        generation_count: v.generation_count,
        ..old
    };
    if !legacy_custom {
        if id.is_none() && !tnb {
            saved.relay_kind = v.relay_kind.unwrap_or(saved.relay_kind);
            if let Some(link) = v.relay_extract_url {
                saved.relay_extract_url = seal_1024_link(&link)?;
            }
        }
        relay_protocol(&saved.relay_kind)?;
        saved.relay = v.relay.trim().into();
        saved.username_template = v.username_template;
        let previous_tnb_origin = tnb_origin(&saved.tnb_server);
        saved.tnb_server = v.tnb_server.trim().into();
        if tnb {
            if let Some(gateway) = v.tnb_relay {
                saved.tnb_relay = gateway.trim().into();
            }
            set_tnb_endpoint_defaults(&mut saved);
        }
        saved.tnb_plan = v.tnb_plan;
        saved.tnb_kind = v.tnb_kind;
        saved.account = seal(v.username, v.password, saved.account.as_deref())?;
        if v.tnb_api_password.is_some() {
            saved.tnb_api_origin = tnb_origin(&saved.tnb_server);
        } else if saved.tnb_api.is_some() && saved.tnb_api_origin.is_none() {
            saved.tnb_api_origin = previous_tnb_origin;
        }
        if !v.tnb_api_username.is_empty() || v.tnb_api_password.is_some() {
            saved.tnb_api = seal(
                v.tnb_api_username,
                v.tnb_api_password,
                saved.tnb_api.as_deref(),
            )?;
        }
        saved.tnb_proxy = seal(
            v.tnb_proxy_username,
            v.tnb_proxy_password,
            saved.tnb_proxy.as_deref(),
        )?;
    }
    if update_custom {
        saved.custom_name = if id.is_some() {
            custom_provider_name
        } else {
            v.custom_name.trim().into()
        };
        if legacy_custom {
            saved.name.clone_from(&saved.custom_name);
        }
        saved.custom_server = v.custom_server.trim().into();
        if let Some(link) = v.custom_extract_url {
            saved.custom_extract_url_dpapi = seal_extract_link(&link)?;
            saved.legacy_custom_extract_url.clear();
        }
        saved.custom_plan = v.custom_plan.trim().into();
        saved.custom_kind = if v.custom_kind.is_empty() {
            saved.custom_kind
        } else {
            v.custom_kind
        };
        saved.custom_website = v.custom_website.trim().into();
        saved.custom_whitelist = v.custom_whitelist.trim().into();
        saved.custom_api = seal(
            v.custom_api_username,
            v.custom_api_password,
            saved.custom_api.as_deref(),
        )?;
        saved.custom_proxy = seal(
            v.custom_proxy_username,
            v.custom_proxy_password,
            saved.custom_proxy.as_deref(),
        )?;
    }
    let mut result = view(saved.clone());
    match id {
        Some(id) => {
            file.custom_providers.insert(id, saved);
        }
        None if legacy_custom => {
            file.legacy_custom_generation = Some(GenerationDefaults::from_stored(&saved));
            GenerationDefaults::from_stored(&file.defaults).apply(&mut saved);
            saved.relay_extract_url = file.defaults.relay_extract_url;
            file.defaults = saved;
        }
        None if tnb => {
            file.tnb_generation = Some(GenerationDefaults::from_stored(&saved));
            file.tnb_defaults = Some(saved);
        }
        None => {
            // Older files share the flat generation fields with the
            // legacy custom provider. Keep those fields before updating 1024Proxy.
            if file.legacy_custom_generation.is_none() {
                file.legacy_custom_generation = Some(GenerationDefaults::from_stored(
                    &file.legacy_custom_stored(),
                ));
            }
            if file.tnb_defaults.is_none() {
                file.tnb_defaults = Some(legacy_tnb_stored(&file));
                if file.tnb_generation.is_none() {
                    file.tnb_generation =
                        Some(GenerationDefaults::from_stored(&legacy_tnb_stored(&file)));
                }
            }
            file.defaults = saved;
        }
    }
    result.custom_providers = file.summaries();
    #[cfg(windows)]
    file.protect_legacy_extract_links()?;
    write_file(&file)?;
    Ok(result)
}

fn validate_built_in_update(v: &ProviderUpdate) -> Result<()> {
    relay(&v.relay)?;
    if !valid_text(&v.username_template, 2048)
        || !v.username_template.contains("{username}")
        || relay_protocol(&v.tnb_kind).is_err()
    {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    let rest = v
        .username_template
        .replace("{username}", "")
        .replace("{country}", "")
        .replace("{state}", "")
        .replace("{city}", "")
        .replace("{location}", "");
    if rest.contains('{') || rest.contains('}') {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    let url =
        url::Url::parse(v.tnb_server.trim()).map_err(|_| anyhow!("provider_defaults_invalid"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/" | "/gen")
        || v.tnb_plan.is_empty()
        || v.tnb_plan.len() > 64
        || !v
            .tnb_plan
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    Ok(())
}

fn validate_custom_update(v: &ProviderUpdate, old_gateway: &str, old_kind: &str) -> Result<()> {
    for text in [
        &v.custom_name,
        &v.custom_server,
        &v.custom_plan,
        &v.custom_website,
        &v.custom_whitelist,
    ] {
        if !valid_text(text, 2048) {
            return Err(anyhow!("provider_defaults_invalid"));
        }
    }
    if !v.custom_kind.is_empty() && !matches!(v.custom_kind.as_str(), "http" | "https" | "socks5") {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    let gateway = v.custom_server.trim();
    if !gateway.is_empty() && (gateway != old_gateway.trim() || v.custom_kind != old_kind) {
        let expected_kind = (!v.custom_kind.is_empty()).then_some(v.custom_kind.as_str());
        custom_gateway(gateway, expected_kind)?;
    }
    for url_text in [&v.custom_website, &v.custom_whitelist] {
        if !url_text.is_empty() {
            let u = url::Url::parse(url_text).map_err(|_| anyhow!("provider_defaults_invalid"))?;
            if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
                return Err(anyhow!("provider_defaults_invalid"));
            }
        }
    }
    if let Some(extract_url) = v
        .custom_extract_url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
    {
        custom_extract_url(extract_url)?;
    }
    Ok(())
}

fn write_file(file: &ProviderFile) -> Result<()> {
    let target = path()?;
    let tmp = target.with_extension("pending");
    fs::write(&tmp, serde_json::to_vec_pretty(file)?)?;
    replace_file(&tmp, &target)
}

pub(crate) fn remap_folder(old: &str, new: &str) -> Result<()> {
    if old == new {
        return Ok(());
    }
    let _guard = WRITE
        .lock()
        .map_err(|_| anyhow!("provider_defaults_busy"))?;
    let mut file = load_file()?;
    let mut changed = false;
    for folder in std::iter::once(&mut file.defaults.folder)
        .chain(
            file.tnb_defaults
                .iter_mut()
                .map(|defaults| &mut defaults.folder),
        )
        .chain(
            file.tnb_generation
                .iter_mut()
                .map(|defaults| &mut defaults.folder),
        )
        .chain(
            file.legacy_custom_generation
                .iter_mut()
                .map(|defaults| &mut defaults.folder),
        )
        .chain(
            file.custom_providers
                .values_mut()
                .map(|provider| &mut provider.folder),
        )
    {
        if folder.trim() == old {
            new.clone_into(folder);
            changed = true;
        }
    }
    if changed {
        write_file(&file)?;
    }
    Ok(())
}

pub fn delete_custom(id: uuid::Uuid) -> Result<()> {
    let _guard = WRITE
        .lock()
        .map_err(|_| anyhow!("provider_defaults_busy"))?;
    let mut file = load_file()?;
    file.custom_providers.remove(&id);
    write_file(&file)
}

#[cfg(not(windows))]
fn replace_file(tmp: &std::path::Path, target: &std::path::Path) -> Result<()> {
    fs::rename(tmp, target)?;
    Ok(())
}

#[cfg(windows)]
fn replace_file(tmp: &std::path::Path, target: &std::path::Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let from: Vec<u16> = tmp
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let to: Vec<u16> = target
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let ok = unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        let error = std::io::Error::last_os_error();
        let _ = fs::remove_file(tmp);
        return Err(error.into());
    }
    Ok(())
}
/// Separate authentication domains. Neither is inferred from the other.
pub fn tnb_credentials(api: bool) -> Result<Credential> {
    let file = load_file()?;
    let v = tnb_stored(&file);
    decode(if api {
        v.tnb_api.as_deref()
    } else {
        v.tnb_proxy.as_deref()
    })
}

fn tnb_origin(server: &str) -> Option<String> {
    url::Url::parse(server)
        .ok()
        .map(|url| url.origin().ascii_serialization())
}

pub(crate) fn tnb_api_credentials_for(
    url: &url::Url,
) -> std::result::Result<Credential, &'static str> {
    let file = load_file().map_err(|_| "tnb_credentials_unavailable")?;
    let defaults = tnb_stored(&file);
    let bound_origin = defaults
        .tnb_api_origin
        .or_else(|| tnb_origin(&defaults.tnb_server));
    let requested_origin = url.origin().ascii_serialization();
    if bound_origin.as_deref() != Some(requested_origin.as_str()) {
        return Err("tnb_api_credentials_required");
    }
    decode(defaults.tnb_api.as_deref()).map_err(|_| "tnb_credentials_unavailable")
}

fn relay_protocol(kind: &str) -> Result<ProxyKind> {
    match kind {
        "http" => Ok(ProxyKind::Http),
        "https" => Ok(ProxyKind::Https),
        "socks5" => Ok(ProxyKind::Socks5),
        _ => Err(anyhow!("provider_defaults_invalid")),
    }
}

fn relay_capabilities(kind: &ProxyKind) -> ProxyCapabilities {
    ProxyCapabilities {
        http: *kind == ProxyKind::Http,
        https: *kind == ProxyKind::Https,
        socks5: *kind == ProxyKind::Socks5,
        connect: matches!(kind, ProxyKind::Http | ProxyKind::Https),
        ..Default::default()
    }
}

pub fn generate_tnb(kind: Option<&str>) -> Result<ProxyEntry> {
    let defaults = tnb_stored(&load_file()?);
    tnb_gateway_entry(&defaults, &defaults.tnb_relay, kind)
}

fn tnb_gateway_entry(defaults: &Stored, gateway: &str, kind: Option<&str>) -> Result<ProxyEntry> {
    let (host, port) = relay(gateway)?;
    let kind = relay_protocol(kind.unwrap_or(&defaults.tnb_kind))?;
    let account = decode(defaults.tnb_proxy.as_deref())?;
    if account.username.is_empty() || account.password.is_empty() {
        return Err(anyhow!("provider_credentials_required"));
    }
    let capabilities = relay_capabilities(&kind);
    Ok(ProxyEntry {
        id: uuid::Uuid::new_v4().to_string(),
        name: format!("{} {host}:{port}", defaults.name),
        kind,
        host,
        port,
        username: account.username,
        password: account.password,
        provider_id: "tnbproxy".into(),
        credential_ref: String::new(),
        provider_options: HashMap::from([("access_mode".into(), "account".into())]),
        capabilities,
        country: String::new(),
        folder: defaults.folder.clone(),
        notes: String::new(),
        proxy_chain_policy: Default::default(),
    })
}

#[derive(Deserialize)]
pub struct TnbAccountOptions {
    #[serde(default)]
    gateway: Option<String>,
    #[serde(default)]
    early_rotation: bool,
}

pub fn generate_tnb_accounts(
    request: GenerateRequest,
    options: TnbAccountOptions,
) -> Result<Vec<ProxyEntry>> {
    let defaults = tnb_stored(&load_file()?);
    tnb_account_entries(&defaults, &request, &options)
}

fn tnb_account_entries(
    defaults: &Stored,
    request: &GenerateRequest,
    options: &TnbAccountOptions,
) -> Result<Vec<ProxyEntry>> {
    if !(1..=1000).contains(&request.count) {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    let minutes = request.session_minutes(defaults, 180)?;
    if minutes == 0 && request.count > 1 {
        return Err(anyhow!("provider_single_gateway"));
    }
    let country = request.country.trim().to_ascii_uppercase();
    let state = request.state.trim();
    let city = request.city.trim();
    if (!country.is_empty()
        && (country.len() != 2 || !country.bytes().all(|b| b.is_ascii_alphabetic())))
        || (!state.is_empty() && country.is_empty())
        || (!city.is_empty() && state.is_empty())
        || !valid_text(state, 128)
        || !valid_text(city, 128)
    {
        return Err(anyhow!("provider_region_invalid"));
    }
    let location = [country.as_str(), state, city]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| part.replace('-', "_"))
        .collect::<Vec<_>>()
        .join("_");
    let gateway = options.gateway.as_deref().unwrap_or(&defaults.tnb_relay);
    let mut base = tnb_gateway_entry(defaults, gateway, request.kind.as_deref())?;
    if !location.is_empty() {
        base.username.push_str(&format!("-loc-{location}"));
    }
    let early_rotation = minutes > 0 && options.early_rotation;
    base.country.clone_from(&country);
    base.provider_options.extend([
        ("country".into(), country),
        ("state".into(), state.into()),
        ("city".into(), city.into()),
        (
            "session_type".into(),
            if minutes > 0 { "sticky" } else { "rotating" }.into(),
        ),
        ("session_minutes".into(), minutes.to_string()),
        ("early_rotation".into(), early_rotation.to_string()),
    ]);

    // TNB's dashboard uses a seven digit sticky session ID and rc-1 for early rotation.
    const SESSION_IDS: u32 = 9_000_000;
    let first = (uuid::Uuid::new_v4().as_u128() as u32) % SESSION_IDS;
    (0..request.count)
        .map(|index| {
            let mut entry = base.clone();
            entry.id = uuid::Uuid::new_v4().to_string();
            if minutes > 0 {
                let sid = 1_000_000 + (first + index) % SESSION_IDS;
                entry
                    .username
                    .push_str(&format!("-sid-{sid}-minute-{minutes}"));
                if early_rotation {
                    entry.username.push_str("-rc-1");
                }
            }
            if entry.kind == ProxyKind::Socks5
                && (entry.username.len() > 255 || entry.password.len() > 255)
            {
                return Err(anyhow!("provider_defaults_invalid"));
            }
            Ok(entry)
        })
        .collect()
}

#[derive(Deserialize)]
pub struct GenerateRequest {
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub custom_provider_id: Option<uuid::Uuid>,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub city: String,
    pub kind: Option<String>,
    #[serde(default)]
    pub session_minutes: Option<u32>,
    #[serde(default)]
    pub session_type: Option<String>,
    #[serde(default = "default_generation_count")]
    pub count: u32,
}

impl GenerateRequest {
    fn session_minutes(&self, defaults: &Stored, limit: u32) -> Result<u32> {
        if let Some(session_type) = self.session_type.as_deref() {
            return match session_type {
                "rotating" | "per_request" => match self.session_minutes {
                    None | Some(0) => Ok(0),
                    Some(_) => Err(anyhow!("provider_defaults_invalid")),
                },
                "sticky" => match self.session_minutes {
                    Some(minutes) if (1..=limit).contains(&minutes) => Ok(minutes),
                    None => Ok(defaults.session_minutes.clamp(1, limit)),
                    Some(_) => Err(anyhow!("provider_defaults_invalid")),
                },
                _ => Err(anyhow!("provider_defaults_invalid")),
            };
        }
        match self.session_minutes {
            Some(minutes) if minutes <= limit => Ok(minutes),
            Some(_) => Err(anyhow!("provider_defaults_invalid")),
            None if defaults.session_type == "sticky" => {
                Ok(defaults.session_minutes.clamp(1, limit))
            }
            None => Ok(0),
        }
    }
}
pub fn generate(v: GenerateRequest) -> Result<ProxyEntry> {
    let mut file = load_file()?;
    let c = match v.custom_provider_id {
        Some(id) => file
            .custom_providers
            .remove(&id)
            .ok_or_else(|| anyhow!("provider_not_found"))?,
        None if v.custom => file.legacy_custom_stored(),
        None => file.defaults,
    };
    generate_entry(&c, &v, uuid::Uuid::new_v4().as_u128() as u32)
}

fn generate_entry(c: &Stored, v: &GenerateRequest, session_id: u32) -> Result<ProxyEntry> {
    if v.custom || v.custom_provider_id.is_some() {
        let mut entry = generate_custom(c, v.kind.as_deref())?;
        if v.custom_provider_id.is_some() {
            let provider_name = custom_provider_name(c);
            if !provider_name.is_empty() {
                entry.name = provider_name.to_owned();
            }
        }
        if let Some(id) = v.custom_provider_id {
            entry
                .provider_options
                .insert("custom_provider_id".into(), id.to_string());
        }
        return Ok(entry);
    }
    let account = decode(c.account.as_deref())?;
    if account.username.is_empty() || account.password.is_empty() {
        return Err(anyhow!("provider_credentials_required"));
    }
    for value in [&v.country, &v.state, &v.city] {
        if value.len() > 128
            || !value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' '))
        {
            return Err(anyhow!("provider_region_invalid"));
        }
    }
    if (!v.country.is_empty()
        && !c.username_template.contains("{country}")
        && !c.username_template.contains("{location}"))
        || (!v.state.is_empty()
            && !c.username_template.contains("{state}")
            && !c.username_template.contains("{location}"))
        || (!v.city.is_empty()
            && !c.username_template.contains("{city}")
            && !c.username_template.contains("{location}"))
    {
        return Err(anyhow!("provider_region_template_required"));
    }
    if (!v.country.is_empty()
        && (v.country.len() != 2 || !v.country.bytes().all(|b| b.is_ascii_alphabetic())))
        || (!v.state.is_empty() && v.country.is_empty())
        || (!v.city.is_empty() && v.state.is_empty())
    {
        return Err(anyhow!("provider_region_invalid"));
    }
    let location = if v.country.is_empty() {
        String::new()
    } else {
        format!(
            "-region-{}{}{}",
            v.country.to_ascii_uppercase(),
            if v.state.is_empty() {
                String::new()
            } else {
                format!("-st-{}", v.state)
            },
            if v.city.is_empty() {
                String::new()
            } else {
                format!("-city-{}", v.city)
            },
        )
    };
    let (host, port) = relay(&c.relay)?;
    let kind = relay_protocol(v.kind.as_deref().unwrap_or(&c.relay_kind))?;
    let capabilities = relay_capabilities(&kind);
    let mut username = c
        .username_template
        .replace("{username}", &account.username)
        .replace("{country}", &v.country.to_ascii_lowercase())
        .replace("{state}", &v.state)
        .replace("{city}", &v.city)
        .replace("{location}", &location);
    let session_minutes = v.session_minutes(c, 120)?;
    if session_minutes > 0 {
        // 1024Proxy dynamic residential sessions use -sid-<id>-t-<minutes>.
        username.push_str(&format!("-sid-{session_id:08x}-t-{session_minutes}"));
    }
    let session_type = if session_minutes == 0 {
        "per_request"
    } else {
        "sticky"
    };
    if username.len() > 255 || account.password.len() > 255 {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    Ok(ProxyEntry {
        id: uuid::Uuid::new_v4().to_string(),
        name: format!(
            "{} {}",
            if c.name.trim().is_empty() {
                "1024Proxy"
            } else {
                c.name.trim()
            },
            if v.country.is_empty() {
                "Global"
            } else {
                &v.country
            }
        ),
        kind,
        host,
        port,
        username,
        password: account.password,
        provider_id: "1024proxy".into(),
        credential_ref: String::new(),
        provider_options: HashMap::from([
            ("country".into(), v.country.clone()),
            ("state".into(), v.state.clone()),
            ("city".into(), v.city.clone()),
            ("folder".into(), c.folder.clone()),
            ("session_type".into(), session_type.into()),
            ("session_minutes".into(), session_minutes.to_string()),
        ]),
        capabilities,
        country: v.country.to_ascii_uppercase(),
        folder: c.folder.clone(),
        notes: String::new(),
        proxy_chain_policy: Default::default(),
    })
}

pub fn generate_many(v: GenerateRequest) -> Result<Vec<ProxyEntry>> {
    let mut file = load_file()?;
    let c = match v.custom_provider_id {
        Some(id) => file
            .custom_providers
            .remove(&id)
            .ok_or_else(|| anyhow!("provider_not_found"))?,
        None if v.custom => file.legacy_custom_stored(),
        None => file.defaults,
    };
    if !(1..=1000).contains(&v.count) {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    let count = v.count;
    if count > 1 && (v.custom || v.custom_provider_id.is_some() || v.session_minutes(&c, 120)? == 0)
    {
        return Err(anyhow!("provider_single_gateway"));
    }
    let first_session_id = uuid::Uuid::new_v4().as_u128() as u32;
    (0..count)
        .map(|index| generate_entry(&c, &v, first_session_id.wrapping_add(index)))
        .collect()
}

fn custom_extract_url(raw: &str) -> Result<url::Url> {
    let invalid = || anyhow!("provider_invalid_extract_url");
    if !valid_text(raw, 2048) {
        return Err(invalid());
    }
    let url = url::Url::parse(raw).map_err(|_| invalid())?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Err(invalid());
    }
    Ok(url)
}

pub async fn extract_custom(
    id: Option<uuid::Uuid>,
    count: u16,
    kind: Option<&str>,
    route: Option<crate::tnbproxy::Route>,
    first_hop_proxy_id: Option<&str>,
) -> Result<Vec<ProxyEntry>> {
    if !(1..=1000).contains(&count) {
        return Err(anyhow!("provider_defaults_invalid"));
    }
    let mut file = load_file()?;
    let provider = match id {
        Some(id) => file
            .custom_providers
            .remove(&id)
            .ok_or_else(|| anyhow!("provider_not_found"))?,
        None => file.legacy_custom_stored(),
    };
    let link = provider
        .custom_extract_link()
        .map_err(|error| anyhow!("{error}"))?;
    let url = custom_extract_url(&link)?;
    let scheme = kind.unwrap_or(&provider.custom_kind);
    let kind = relay_protocol(scheme)?;
    let api = decode(provider.custom_api.as_deref())?;
    let api = match (api.username.is_empty(), api.password.is_empty()) {
        (true, true) => None,
        (false, false) => Some(api),
        _ => return Err(anyhow!("tnb_api_credentials_required")),
    };
    let exit = decode(provider.custom_proxy.as_deref())?;
    let effective_route = route.unwrap_or_else(|| provider.effective_extract_route());
    let effective_first_hop = first_hop_proxy_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            let value = provider.extract_first_hop_proxy_id.trim();
            (!value.is_empty()).then_some(value)
        });
    let body = crate::tnbproxy::fetch_proxy_list(url, api, effective_route, effective_first_hop)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let text = std::str::from_utf8(&body).map_err(|_| anyhow!("tnb_invalid_response"))?;
    let mut entries = Vec::new();
    for line in text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if entries.len() == usize::from(count) {
            break;
        }
        let mut entry = crate::tnbproxy::parse_proxy_line(line, kind.clone(), scheme)
            .map_err(|e| anyhow!("{e}"))?;
        apply_custom_metadata(&mut entry, &provider, id);
        if entry.username.is_empty() && entry.password.is_empty() {
            entry.username.clone_from(&exit.username);
            entry.password.clone_from(&exit.password);
        }
        entries.push(entry);
    }
    if entries.is_empty() {
        return Err(anyhow!("tnb_no_proxies"));
    }
    Ok(entries)
}

fn apply_custom_metadata(entry: &mut ProxyEntry, provider: &Stored, id: Option<uuid::Uuid>) {
    entry.provider_id = "custom".into();
    if let Some(id) = id {
        entry
            .provider_options
            .insert("custom_provider_id".into(), id.to_string());
    }
    entry.folder = provider.folder.clone();
    entry.country = provider.country.trim().to_ascii_uppercase();
    entry
        .provider_options
        .insert("folder".into(), provider.folder.clone());
    entry
        .provider_options
        .insert("country".into(), entry.country.clone());
    entry
        .provider_options
        .insert("state".into(), provider.state.clone());
    entry
        .provider_options
        .insert("city".into(), provider.city.clone());
    entry
        .provider_options
        .insert("session_type".into(), provider.session_type.clone());
    entry.provider_options.insert(
        "session_minutes".into(),
        provider.session_minutes.to_string(),
    );
    let provider_name = if id.is_some() {
        custom_provider_name(provider)
    } else {
        provider.custom_name.trim()
    };
    if !provider_name.is_empty() {
        entry.name = if entry.name.trim().is_empty() {
            provider_name.to_owned()
        } else {
            format!("{provider_name} · {}", entry.name.trim())
        };
    }
}

fn custom_gateway(raw: &str, kind: Option<&str>) -> Result<(String, u16)> {
    let invalid = || anyhow!("provider_invalid_relay");
    let gateway = url::Url::parse(raw).map_err(|_| invalid())?;
    if relay_protocol(gateway.scheme()).is_err()
        || kind.is_some_and(|expected| gateway.scheme() != expected)
        || !matches!(gateway.path(), "" | "/")
        || !gateway.username().is_empty()
        || gateway.password().is_some()
        || gateway.query().is_some()
        || gateway.fragment().is_some()
    {
        return Err(invalid());
    }
    let host = gateway.host_str().ok_or_else(invalid)?.to_owned();
    let port = gateway
        .port_or_known_default()
        .filter(|port| *port != 0)
        .ok_or_else(invalid)?;
    Ok((host, port))
}

fn generate_custom(c: &Stored, kind: Option<&str>) -> Result<ProxyEntry> {
    let (host, port) = custom_gateway(&c.custom_server, Some(&c.custom_kind))?;
    let kind = relay_protocol(kind.unwrap_or(&c.custom_kind))
        .map_err(|_| anyhow!("provider_invalid_relay"))?;
    let account = decode(c.custom_proxy.as_deref())?;
    let country = c.country.trim().to_uppercase();
    let capabilities = relay_capabilities(&kind);
    Ok(ProxyEntry {
        id: uuid::Uuid::new_v4().to_string(),
        name: if c.custom_name.trim().is_empty() {
            format!("{host}:{port}")
        } else {
            c.custom_name.trim().to_owned()
        },
        kind,
        host,
        port,
        username: account.username,
        password: account.password,
        provider_id: "custom".into(),
        credential_ref: String::new(),
        provider_options: HashMap::from([
            ("folder".into(), c.folder.clone()),
            ("country".into(), country.clone()),
            ("state".into(), c.state.clone()),
            ("city".into(), c.city.clone()),
            ("session_type".into(), c.session_type.clone()),
            ("session_minutes".into(), c.session_minutes.to_string()),
        ]),
        capabilities,
        country,
        folder: c.folder.clone(),
        notes: String::new(),
        proxy_chain_policy: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tnb_account_generates_dashboard_locations_and_distinct_sticky_sessions() {
        let defaults = Stored {
            tnb_proxy: seal("fixture".into(), Some("fixture-password".into()), None).unwrap(),
            ..Default::default()
        };
        let mut request: GenerateRequest = serde_json::from_value(serde_json::json!({
            "country": "eg", "state": "Cairo", "city": "New-Cairo",
            "count": 2, "session_type": "sticky", "session_minutes": 180, "kind": "http",
        }))
        .unwrap();
        let options = TnbAccountOptions {
            gateway: Some("usdata.adv.tnbproxy.com:4104".into()),
            early_rotation: true,
        };
        let entries = tnb_account_entries(&defaults, &request, &options).unwrap();
        assert_eq!(entries.len(), 2);
        assert_ne!(entries[0].username, entries[1].username);
        for entry in entries {
            assert_eq!(entry.host, "usdata.adv.tnbproxy.com");
            assert_eq!(entry.port, 4104);
            assert_eq!(entry.kind, ProxyKind::Http);
            assert_eq!(entry.country, "EG");
            assert!(entry
                .username
                .starts_with("fixture-loc-EG_Cairo_New_Cairo-sid-"));
            assert!(entry.username.ends_with("-minute-180-rc-1"));
            assert_eq!(entry.provider_options["early_rotation"], "true");
        }

        request.session_type = Some("rotating".into());
        request.session_minutes = Some(0);
        assert_eq!(
            tnb_account_entries(&defaults, &request, &options)
                .err()
                .unwrap()
                .to_string(),
            "provider_single_gateway"
        );
        request.count = 1;
        let entries = tnb_account_entries(&defaults, &request, &options).unwrap();
        assert_eq!(entries[0].username, "fixture-loc-EG_Cairo_New_Cairo");
        assert_eq!(entries[0].provider_options["early_rotation"], "false");
    }

    #[test]
    fn custom_gateway_uses_only_proxy_credentials_and_rejects_api_paths() {
        let mut stored = Stored {
            custom_name: "Custom EU gateway".into(),
            country: "de".into(),
            custom_server: "socks5://[2001:db8::1]:3000".into(),
            custom_kind: "socks5".into(),
            custom_api: seal("api-user".into(), Some("api-secret".into()), None).unwrap(),
            ..Stored::default()
        };
        let entry = generate_custom(&stored, None).unwrap();
        assert_eq!(entry.name, "Custom EU gateway");
        assert_eq!(entry.kind, ProxyKind::Socks5);
        assert_eq!(entry.country, "DE");
        assert_eq!(
            entry.provider_options.get("country").map(String::as_str),
            Some("DE")
        );
        assert!(entry.username.is_empty() && entry.password.is_empty());
        stored.custom_proxy = seal("proxy-user".into(), Some("proxy-secret".into()), None).unwrap();
        let entry = generate_custom(&stored, Some("https")).unwrap();
        assert_eq!(entry.username, "proxy-user");
        assert_eq!(entry.password, "proxy-secret");
        assert_eq!(entry.kind, ProxyKind::Https);
        assert_eq!(entry.port, 3000);
        stored.custom_server.push_str("/gen");
        assert!(generate_custom(&stored, None).is_err());
    }
    #[test]
    fn custom_gateway_declares_capabilities_for_each_protocol() {
        for (custom_kind, custom_server, expected) in [
            (
                "http",
                "http://gateway.example:8080",
                crate::space::proxy::ProxyCapabilities {
                    http: true,
                    connect: true,
                    ..Default::default()
                },
            ),
            (
                "https",
                "https://gateway.example:8443",
                crate::space::proxy::ProxyCapabilities {
                    https: true,
                    connect: true,
                    ..Default::default()
                },
            ),
            (
                "socks5",
                "socks5://gateway.example:1080",
                crate::space::proxy::ProxyCapabilities {
                    socks5: true,
                    ..Default::default()
                },
            ),
        ] {
            let entry = generate_custom(
                &Stored {
                    custom_kind: custom_kind.into(),
                    custom_server: custom_server.into(),
                    ..Stored::default()
                },
                None,
            )
            .unwrap();
            assert_eq!(entry.capabilities, expected, "{custom_kind}");
        }
    }
    #[test]
    fn custom_extract_metadata_is_uniform_and_keeps_provider_identity() {
        let mut entry = crate::tnbproxy::parse_proxy_line(
            "socks5://node.example:1080",
            ProxyKind::Socks5,
            "socks5",
        )
        .unwrap();
        let provider_id = uuid::Uuid::new_v4();
        let provider = Stored {
            name: "Canonical provider".into(),
            custom_name: "Legacy provider".into(),
            folder: "Residential/Europe".into(),
            country: "de".into(),
            state: "Bavaria".into(),
            city: "Munich".into(),
            session_type: "sticky".into(),
            session_minutes: 90,
            ..Stored::default()
        };
        apply_custom_metadata(&mut entry, &provider, Some(provider_id));
        assert_eq!(entry.provider_id, "custom");
        assert_eq!(entry.name, "Canonical provider · node.example:1080");
        assert_eq!(entry.folder, "Residential/Europe");
        assert_eq!(entry.country, "DE");
        assert_eq!(
            entry.provider_options["custom_provider_id"],
            provider_id.to_string()
        );
        assert_eq!(entry.provider_options["state"], "Bavaria");
        assert_eq!(entry.provider_options["city"], "Munich");
        assert_eq!(entry.provider_options["session_type"], "sticky");
        assert_eq!(entry.provider_options["session_minutes"], "90");
    }
    #[test]
    fn custom_provider_generation_prefers_canonical_name() {
        let provider_id = uuid::Uuid::new_v4();
        let provider = Stored {
            name: "Canonical provider".into(),
            custom_name: "Legacy provider".into(),
            custom_server: "http://gateway.example:8080".into(),
            custom_kind: "http".into(),
            ..Stored::default()
        };
        let entry = generate_entry(
            &provider,
            &GenerateRequest {
                custom: true,
                custom_provider_id: Some(provider_id),
                country: String::new(),
                state: String::new(),
                city: String::new(),
                kind: None,
                session_minutes: None,
                session_type: None,
                count: 1,
            },
            1,
        )
        .unwrap();
        assert_eq!(entry.name, "Canonical provider");
        assert_eq!(
            entry.provider_options["custom_provider_id"],
            provider_id.to_string()
        );
    }
    #[test]
    fn provider_defaults_are_non_secret_and_tnb_use_hk() {
        let v = view(Stored::default());
        assert_eq!(v.tnb_server, TNB_API_SERVER);
        assert_eq!(v.tnb_relay, TNB_GATEWAY);
        assert_eq!(v.tnb_kind, "socks5");
        assert_eq!(v.custom_kind, "socks5");
        assert_eq!(v.session_type, "sticky");
        assert_eq!(v.session_minutes, 180);
        assert_eq!(v.generation_count, 10);
        assert_eq!(v.relay_kind, "socks5");
        let json = serde_json::to_value(v).unwrap();
        assert!(json.get("account").is_none());
        assert_eq!(json["password_saved"], false);
    }
    #[test]
    fn relay_rejects_credentials_and_missing_port() {
        assert!(relay("u:p@example.com:3000").is_err());
        assert!(relay("example.com").is_err());
        assert_eq!(
            relay("us.1024proxy.io:3000").unwrap(),
            ("us.1024proxy.io".into(), 3000)
        );
    }
    #[cfg(windows)]
    #[test]
    fn provider_defaults_encrypt_separate_credentials_and_restore_after_edit() {
        let _root = store::test_root("provider-defaults");
        assert_eq!(get_for(None, false, true).unwrap().name, "TNBProxy");
        let update = |password, tnb: bool| ProviderUpdate {
            name: if tnb { "TNBProxy" } else { "1024Proxy" }.into(),
            folder: String::new(),
            country: String::new(),
            state: String::new(),
            city: String::new(),
            use_system_proxy: true,
            extract_route: None,
            extract_first_hop_proxy_id: String::new(),
            connection_method: None,
            early_rotation: None,
            session_type: default_session_type(),
            session_minutes: default_session_minutes(),
            generation_count: default_generation_count(),
            relay: "us.1024proxy.io:3000".into(),
            relay_kind: None,
            relay_extract_url: None,
            username: if tnb {
                String::new()
            } else {
                "synthetic-user".into()
            },
            username_template: "{username}-country-{country}".into(),
            password,
            tnb_server: "http://usdata.adv.tnbproxy.com:9090".into(),
            tnb_relay: None,
            tnb_plan: "advanced_traffic".into(),
            tnb_kind: "socks5".into(),
            tnb_api_username: if tnb {
                "extract-user".into()
            } else {
                String::new()
            },
            tnb_api_password: if tnb {
                Some("extract-secret".into())
            } else {
                None
            },
            tnb_proxy_username: if tnb {
                "exit-user".into()
            } else {
                String::new()
            },
            tnb_proxy_password: if tnb {
                Some("exit-secret".into())
            } else {
                None
            },
            custom_name: "Custom provider".into(),
            custom_server: String::new(),
            custom_extract_url: None,
            custom_plan: String::new(),
            custom_kind: "http".into(),
            custom_website: String::new(),
            custom_whitelist: String::new(),
            custom_api_username: String::new(),
            custom_api_password: None,
            custom_proxy_username: String::new(),
            custom_proxy_password: None,
        };
        save_for(None, false, true, update(None, true)).unwrap();
        save(update(Some("provider-secret".into()), false)).unwrap();
        let body = fs::read_to_string(path().unwrap()).unwrap();
        for s in [
            "provider-secret",
            "synthetic-user",
            "extract-secret",
            "exit-secret",
        ] {
            assert!(!body.contains(s));
        }
        assert!(save(update(None, false)).unwrap().password_saved);
        let e = generate(GenerateRequest {
            custom: false,
            custom_provider_id: None,
            country: "EG".into(),
            state: String::new(),
            city: String::new(),
            kind: None,
            session_minutes: None,
            session_type: None,
            count: 1,
        })
        .unwrap();
        assert!(e.username.starts_with("synthetic-user-country-eg-sid-"));
        assert!(e.username.ends_with("-t-120"));
        assert_eq!(e.name, "1024Proxy EG");
        assert_eq!(e.kind, ProxyKind::Socks5);
        assert_eq!(e.password, "provider-secret");
        assert_eq!(
            e.provider_options.get("country").map(String::as_str),
            Some("EG")
        );
        assert_eq!(
            e.provider_options.get("session_type").map(String::as_str),
            Some("sticky")
        );
        assert_eq!(
            e.provider_options
                .get("session_minutes")
                .map(String::as_str),
            Some("120")
        );
        let rotating = generate(GenerateRequest {
            custom: false,
            custom_provider_id: None,
            country: "EG".into(),
            state: String::new(),
            city: String::new(),
            kind: None,
            session_minutes: None,
            session_type: Some("rotating".into()),
            count: 1,
        })
        .unwrap();
        assert_eq!(rotating.username, "synthetic-user-country-eg");
        assert_eq!(rotating.provider_options["session_type"], "per_request");
        assert_eq!(rotating.provider_options["session_minutes"], "0");
        let rotating_defaults = Stored {
            session_type: "rotating".into(),
            session_minutes: 45,
            ..load().unwrap()
        };
        let rotating_without_request_override = GenerateRequest {
            custom: false,
            custom_provider_id: None,
            country: "EG".into(),
            state: String::new(),
            city: String::new(),
            kind: None,
            session_minutes: None,
            session_type: None,
            count: 1,
        };
        let legacy =
            generate_entry(&rotating_defaults, &rotating_without_request_override, 1).unwrap();
        assert_eq!(legacy.username, rotating.username);
        assert_eq!(legacy.provider_options["session_type"], "per_request");
        let per_request = generate(GenerateRequest {
            custom: false,
            custom_provider_id: None,
            country: "EG".into(),
            state: String::new(),
            city: String::new(),
            kind: None,
            session_minutes: Some(0),
            session_type: None,
            count: 1,
        })
        .unwrap();
        assert_eq!(
            per_request
                .provider_options
                .get("session_type")
                .map(String::as_str),
            Some("per_request")
        );
        assert_eq!(
            per_request
                .provider_options
                .get("session_minutes")
                .map(String::as_str),
            Some("0")
        );
        let invalid_session = generate(GenerateRequest {
            custom: false,
            custom_provider_id: None,
            country: "EG".into(),
            state: String::new(),
            city: String::new(),
            kind: None,
            session_minutes: Some(45),
            session_type: Some("unsupported".into()),
            count: 1,
        });
        assert!(
            matches!(invalid_session, Err(error) if error.to_string() == "provider_defaults_invalid")
        );
        let many = generate_many(GenerateRequest {
            custom: false,
            custom_provider_id: None,
            country: "EG".into(),
            state: String::new(),
            city: String::new(),
            kind: Some("http".into()),
            session_minutes: None,
            session_type: None,
            count: 3,
        })
        .unwrap();
        assert_eq!(many.len(), 3);
        assert!(many.iter().all(|entry| entry.kind == ProxyKind::Http
            && entry.capabilities.http
            && entry.capabilities.connect
            && !entry.capabilities.socks5));
        assert_eq!(get().unwrap().relay_kind, "socks5");
        assert!(!many[0].same_proxy(&many[1]));
        assert!(!many[1].same_proxy(&many[2]));
        assert!(!many[0].same_proxy(&many[2]));
        for invalid_count in [0, 1001] {
            let invalid = generate_many(GenerateRequest {
                custom: false,
                custom_provider_id: None,
                country: "EG".into(),
                state: String::new(),
                city: String::new(),
                kind: None,
                session_minutes: None,
                session_type: None,
                count: invalid_count,
            });
            assert!(
                matches!(invalid, Err(error) if error.to_string() == "provider_defaults_invalid")
            );
        }
        let stored = Stored {
            username_template: "{username}{location}".into(),
            ..load().unwrap()
        };
        let city_entry = generate_entry(
            &stored,
            &GenerateRequest {
                custom: false,
                custom_provider_id: None,
                country: "US".into(),
                state: "Louisiana".into(),
                city: "New Orleans".into(),
                kind: None,
                session_minutes: None,
                session_type: None,
                count: 1,
            },
            1,
        )
        .unwrap();
        assert_eq!(
            city_entry.username,
            "synthetic-user-region-US-st-Louisiana-city-New Orleans-sid-00000001-t-120"
        );
        assert_eq!(tnb_credentials(true).unwrap().username, "extract-user");
        assert_eq!(tnb_credentials(false).unwrap().username, "exit-user");
        assert!(!serde_json::to_string(&get().unwrap())
            .unwrap()
            .contains("secret"));

        // Exercise migration from the former flat file, including its saved credentials.
        let tnb = tnb_stored(&load_file().unwrap());
        let mut legacy_stored = load().unwrap();
        legacy_stored.tnb_api = tnb.tnb_api;
        legacy_stored.tnb_proxy = tnb.tnb_proxy;
        let mut legacy_file = serde_json::to_value(legacy_stored).unwrap();
        legacy_file.as_object_mut().unwrap().remove("relay_kind");
        fs::write(path().unwrap(), serde_json::to_vec(&legacy_file).unwrap()).unwrap();
        assert_eq!(get().unwrap().relay_kind, "socks5");
        assert_eq!(get_for(None, false, true).unwrap().name, "TNBProxy");
        let first = uuid::Uuid::new_v4();
        let second = uuid::Uuid::new_v4();
        let custom = |name: &str, gateway: &str, password: &str| {
            let mut v = update(None, false);
            v.custom_name = name.into();
            v.custom_server = gateway.into();
            v.custom_proxy_username = name.into();
            v.custom_proxy_password = Some(password.into());
            v
        };
        let request = |id| GenerateRequest {
            custom: true,
            custom_provider_id: Some(id),
            country: String::new(),
            state: String::new(),
            city: String::new(),
            kind: None,
            session_minutes: None,
            session_type: None,
            count: 1,
        };
        save_for(
            Some(first),
            true,
            false,
            custom("First", "http://first.example:8080", "first-secret"),
        )
        .unwrap();
        save_for(
            Some(second),
            true,
            false,
            custom("Second", "http://second.example:8081", "second-secret"),
        )
        .unwrap();
        assert_eq!(get().unwrap().custom_providers.len(), 2);
        assert_eq!(generate(request(first)).unwrap().password, "first-secret");
        let entry = generate(request(second)).unwrap();
        assert_eq!(entry.host, "second.example");
        assert_eq!(entry.password, "second-secret");
        assert_eq!(
            entry.provider_options["custom_provider_id"],
            second.to_string()
        );
        let static_many = generate_many(GenerateRequest {
            custom: true,
            custom_provider_id: Some(second),
            country: String::new(),
            state: String::new(),
            city: String::new(),
            kind: None,
            session_minutes: None,
            session_type: None,
            count: 2,
        });
        assert!(
            matches!(static_many, Err(error) if error.to_string() == "provider_single_gateway")
        );
        assert_eq!(tnb_credentials(false).unwrap().password, "exit-secret");
        let second_view =
            serde_json::to_string(&get_for(Some(second), false, false).unwrap()).unwrap();
        assert!(!second_view.contains("second-secret"));
        delete_custom(first).unwrap();
        assert_eq!(get().unwrap().custom_providers.len(), 1);
        assert!(generate(request(first)).is_err());
        let stale = save_for(
            Some(first),
            false,
            false,
            custom("First", "http://first.example:8080", "first-secret"),
        );
        assert!(matches!(stale, Err(error) if error.to_string() == "provider_not_found"));
        assert_eq!(generate(request(second)).unwrap().password, "second-secret");

        let api = uuid::Uuid::new_v4();
        let mut only_api = custom("API only", "", "api-exit-secret");
        let api_link = "https://feed.example/proxies?format=txt%2Fplain&key=fixture";
        only_api.custom_extract_url = Some(api_link.into());
        only_api.custom_api_username = "api-user".into();
        only_api.custom_api_password = Some("api-basic-secret".into());
        save_for(Some(api), true, false, only_api).unwrap();
        let api_view = get_for(Some(api), false, false).unwrap();
        assert!(api_view.custom_server.is_empty());
        assert!(api_view.custom_extract_url_saved);
        assert!(serde_json::to_value(&api_view)
            .unwrap()
            .get("custom_extract_url")
            .is_none());
        assert!(!fs::read_to_string(path().unwrap())
            .unwrap()
            .contains(api_link));
        assert!(api_view.custom_api_password_saved && api_view.custom_proxy_password_saved);
        let file = load_file().unwrap();
        let stored_api = &file.custom_providers[&api];
        assert_eq!(stored_api.custom_extract_link().unwrap(), api_link);
        assert_eq!(
            decode(stored_api.custom_api.as_deref()).unwrap().password,
            "api-basic-secret"
        );
        assert_eq!(
            decode(stored_api.custom_proxy.as_deref()).unwrap().password,
            "api-exit-secret"
        );
        assert_eq!(generate(request(second)).unwrap().password, "second-secret");

        let mut both = custom(
            "Gateway and feed",
            "http://gateway.example:8082",
            "exit-secret",
        );
        both.custom_extract_url = Some("https://feed.example/proxies".into());
        both.folder = "Original".into();
        let both_id = uuid::Uuid::new_v4();
        save_for(Some(both_id), true, false, both).unwrap();
        let static_many = generate_many(GenerateRequest {
            custom: false,
            count: 2,
            ..request(both_id)
        });
        assert!(
            matches!(static_many, Err(error) if error.to_string() == "provider_single_gateway")
        );

        let mut tnb = update(None, true);
        tnb.name = "TNB fixture".into();
        tnb.folder = " Original ".into();
        tnb.country = "EG".into();
        tnb.generation_count = 4;
        save_for(None, false, true, tnb).unwrap();
        assert_eq!(get().unwrap().name, "1024Proxy");
        let mut relay = update(None, false);
        relay.name = "Relay fixture".into();
        relay.relay_kind = Some("http".into());
        relay.folder = "Original".into();
        relay.country = "US".into();
        relay.generation_count = 2;
        relay.session_minutes = 180;
        save(relay).unwrap();
        let tnb = get_for(None, false, true).unwrap();
        assert_eq!((tnb.country.as_str(), tnb.generation_count), ("EG", 4));
        assert_eq!(tnb.name, "TNB fixture");
        let relay = get().unwrap();
        assert_eq!((relay.country.as_str(), relay.generation_count), ("US", 2));
        assert_eq!(relay.name, "Relay fixture");
        assert_eq!(relay.relay_kind, "http");
        assert_eq!(
            generate(rotating_without_request_override).unwrap().kind,
            ProxyKind::Http
        );
        assert_eq!(relay.session_minutes, 120);

        for (old, new) in [("Original", "Renamed"), ("Renamed", "")] {
            remap_folder(old, new).unwrap();
            assert_eq!(get().unwrap().folder, new);
            assert_eq!(get_for(None, false, true).unwrap().folder, new);
            assert_eq!(get_for(Some(both_id), false, false).unwrap().folder, new);
            assert_eq!(generate(request(second)).unwrap().password, "second-secret");
        }

        // Older files split generation settings but did not store a separate TNB name.
        let mut legacy = serde_json::to_value(load_file().unwrap()).unwrap();
        legacy["tnb_generation"]
            .as_object_mut()
            .unwrap()
            .remove("name");
        fs::write(path().unwrap(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let tnb = get_for(None, false, true).unwrap();
        assert_eq!(
            (tnb.name.as_str(), tnb.country.as_str()),
            ("TNBProxy", "EG")
        );
        assert_eq!(get().unwrap().name, "Relay fixture");

        // Simulate an unreadable sealed value after copying the data to another account.
        let mut file = load_file().unwrap();
        let unreadable = "aW52YWxpZC1kcGFwaS1ibG9i";
        file.tnb_defaults.as_mut().unwrap().tnb_api = Some(unreadable.into());
        write_file(&file).unwrap();
        let tnb = get_for(None, false, true).unwrap();
        assert_eq!(tnb.country, "EG");
        assert!(tnb.tnb_api_username.is_empty());
        assert!(tnb.tnb_api_password_saved);
        assert_eq!(tnb.unavailable_credentials, ["tnb_api_password"]);
        assert_eq!(
            tnb_credentials(true).err().unwrap().to_string(),
            "provider_credentials_unavailable"
        );
        let mut update = serde_json::to_value(tnb).unwrap();
        assert!(!update.to_string().contains(unreadable));
        update["folder"] = "Imported".into();
        save_for(
            None,
            false,
            true,
            serde_json::from_value(update.clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(
            tnb_stored(&load_file().unwrap()).tnb_api.as_deref(),
            Some(unreadable)
        );
        update["tnb_api_username"] = "new-extract-user".into();
        update["tnb_api_password"] = "new-extract-password".into();
        let tnb = save_for(None, false, true, serde_json::from_value(update).unwrap()).unwrap();
        assert!(tnb.unavailable_credentials.is_empty());
        assert_eq!(tnb.folder, "Imported");
        assert_eq!(tnb_credentials(true).unwrap().username, "new-extract-user");
        assert_eq!(tnb_credentials(false).unwrap().username, "exit-user");
    }

    #[cfg(windows)]
    #[test]
    fn provider_modes_and_1024_console_link_stay_in_their_own_scope() {
        let _root = store::test_root("provider-method-and-link");
        let link = "https://api.1024proxy.com/extract?region=27&key=a%2Bb%2F";
        let mut relay = serde_json::to_value(get().unwrap()).unwrap();
        relay["connection_method"] = "api".into();
        relay["relay_extract_url"] = link.into();
        let saved = save(serde_json::from_value(relay).unwrap()).unwrap();
        assert!(saved.relay_extract_url_saved);
        let response = serde_json::to_value(saved).unwrap();
        assert_eq!(response["connection_method"], "api");
        assert!(response.get("relay_extract_url").is_none());
        assert!(!fs::read_to_string(path().unwrap()).unwrap().contains(link));
        assert_eq!(saved_1024_extract_link().unwrap(), link);

        let tnb = serde_json::to_value(get_for(None, false, true).unwrap()).unwrap();
        assert!(tnb.get("connection_method").is_none());
        let mut legacy_custom = serde_json::to_value(get_legacy_custom().unwrap()).unwrap();
        assert!(legacy_custom.get("connection_method").is_none());
        legacy_custom["connection_method"] = "account".into();
        legacy_custom["early_rotation"] = true.into();
        save_legacy_custom(serde_json::from_value(legacy_custom).unwrap()).unwrap();
        let custom = serde_json::to_value(get_legacy_custom().unwrap()).unwrap();
        assert_eq!(custom["connection_method"], "account");
        assert_eq!(custom["early_rotation"], true);
        assert_eq!(custom["relay_extract_url_saved"], false);
        assert_eq!(saved_1024_extract_link().unwrap(), link);

        let mut relay = serde_json::to_value(get().unwrap()).unwrap();
        assert_eq!(relay["connection_method"], "api");
        assert_eq!(relay["early_rotation"], false);
        relay["relay_extract_url"] = "http://api.1024proxy.com/extract?region=27".into();
        assert!(matches!(
            save(serde_json::from_value(relay.clone()).unwrap()),
            Err(error) if error.to_string() == "provider_invalid_extract_url"
        ));
        assert_eq!(saved_1024_extract_link().unwrap(), link);
        relay["relay_extract_url"] = "".into();
        let cleared = save(serde_json::from_value(relay).unwrap()).unwrap();
        assert!(!cleared.relay_extract_url_saved);
        assert_eq!(
            saved_1024_extract_link().unwrap_err(),
            "provider_invalid_extract_url"
        );
    }

    #[cfg(windows)]
    #[test]
    fn legacy_custom_extract_links_are_protected_on_save_and_clear_per_provider() {
        let _root = store::test_root("legacy-custom-extract-links");
        let id = uuid::Uuid::new_v4();
        let shared_link = "https://feed.example/shared?key=old-shared%2B";
        let custom_link = "https://feed.example/custom?key=old-custom%2B";
        let mut file = load_file().unwrap();
        file.defaults.legacy_custom_extract_url = shared_link.into();
        file.custom_providers.insert(
            id,
            Stored {
                name: "Fixture provider".into(),
                legacy_custom_extract_url: custom_link.into(),
                ..Stored::default()
            },
        );
        write_file(&file).unwrap();

        let saved = get_for(Some(id), false, false).unwrap();
        assert!(saved.custom_extract_url_saved);
        let view = serde_json::to_value(saved).unwrap();
        assert!(view.get("custom_extract_url").is_none());
        assert!(view.get("custom_extract_url_dpapi").is_none());
        assert_eq!(
            load_file().unwrap().custom_providers[&id]
                .custom_extract_link()
                .unwrap(),
            custom_link
        );

        let mut replace = view;
        let replacement = "https://feed.example/new?key=replacement%2B";
        replace["custom_extract_url"] = replacement.into();
        save_for(
            Some(id),
            false,
            false,
            serde_json::from_value(replace).unwrap(),
        )
        .unwrap();
        let serialized = fs::read_to_string(path().unwrap()).unwrap();
        for link in [shared_link, custom_link, replacement] {
            assert!(!serialized.contains(link));
        }
        let file = load_file().unwrap();
        assert_eq!(file.defaults.custom_extract_link().unwrap(), shared_link);
        assert_eq!(
            file.custom_providers[&id].custom_extract_link().unwrap(),
            replacement
        );

        let mut clear = serde_json::to_value(get_for(Some(id), false, false).unwrap()).unwrap();
        clear["custom_extract_url"] = "".into();
        let saved = save_for(
            Some(id),
            false,
            false,
            serde_json::from_value(clear).unwrap(),
        )
        .unwrap();
        assert!(!saved.custom_extract_url_saved);
        assert!(
            !get_for(Some(id), false, false)
                .unwrap()
                .custom_extract_url_saved
        );
        assert_eq!(
            load_file().unwrap().defaults.custom_extract_link().unwrap(),
            shared_link
        );
    }

    #[test]
    fn custom_extract_url_requires_https_without_url_credentials() {
        let url = custom_extract_url("https://feed.example/proxies?format=txt%2Fplain").unwrap();
        assert_eq!(url.query(), Some("format=txt%2Fplain"));
        for raw in [
            "http://feed.example/proxies",
            "https://user:password@feed.example/proxies",
            "https://feed.example/proxies#fragment",
        ] {
            assert!(custom_extract_url(raw).is_err());
        }
    }

    #[test]
    fn custom_protocol_change_revalidates_unchanged_gateway_scheme() {
        let mut update: ProviderUpdate = serde_json::from_value(serde_json::json!({
            "name": "Custom",
            "relay": "us.1024proxy.io:3000",
            "username": "",
            "username_template": "{username}",
            "tnb_server": "http://hkdata.adv.tnbproxy.com:9090",
            "tnb_plan": "advanced_traffic",
            "tnb_kind": "socks5",
            "custom_server": "http://gateway.example:8080",
            "custom_kind": "socks5"
        }))
        .unwrap();
        assert!(validate_custom_update(&update, "http://gateway.example:8080", "http").is_err());
        update.custom_kind = "http".into();
        assert!(validate_custom_update(&update, "http://gateway.example:8080", "http").is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn extract_route_and_first_hop_proxy_id_persist_and_fallback_cleanly() {
        let _root = store::test_root("provider-extract-route");
        let legacy = Stored {
            use_system_proxy: false,
            extract_route: None,
            ..Stored::default()
        };
        assert_eq!(legacy.effective_extract_route(), crate::tnbproxy::Route::Direct);

        let mut payload = serde_json::to_value(get_for(None, false, true).unwrap()).unwrap();
        payload["extract_route"] = "first_hop".into();
        payload["extract_first_hop_proxy_id"] = "proxy-first-hop-1".into();
        let saved = save_for(
            None,
            false,
            true,
            serde_json::from_value(payload).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.extract_route, crate::tnbproxy::Route::FirstHop);
        assert_eq!(saved.extract_first_hop_proxy_id, "proxy-first-hop-1");
        assert!(!saved.use_system_proxy);

        let reloaded = get_for(None, false, true).unwrap();
        assert_eq!(reloaded.extract_route, crate::tnbproxy::Route::FirstHop);
        assert_eq!(reloaded.extract_first_hop_proxy_id, "proxy-first-hop-1");
    }
}
