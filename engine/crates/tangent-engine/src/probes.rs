//! Native implementations of the browser's page probes.
//!
//! In the GeckoView path the app injects JavaScript into every page (`ThemeColorProbe`,
//! `LoginFieldProbe`, `OtpAutofill`) and reads answers back over a `window.prompt` bridge that has
//! to be nonce-guarded against page script. With our own engine these are direct, read-only
//! queries against the DOM and *computed layout*: nothing is injected, nothing runs in the page's
//! script realm, and page script cannot observe, spoof or intercept them.
//!
//! Heuristics are ported from the Kotlin/JS originals so both engines behave the same; keep them
//! in sync (and keep invariant #15's rule: never visibility-blind — identifier-first IdPs keep a
//! hidden decoy password input in the DOM).

use blitz_dom::{BaseDocument, LocalName, Node, NodeId};

/// Which step of a sign-in form is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginStage {
    /// A visible password field (with its best-guess username field, if any).
    Password,
    /// No visible password field, but a visible identity-looking field: identifier-first step one.
    Identifier,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginFields {
    pub stage: LoginStage,
    pub password: Option<NodeId>,
    pub username: Option<NodeId>,
}

fn attr<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.element_data()?.attr(LocalName::from(name))
}

fn input_type(node: &Node) -> String {
    attr(node, "type").unwrap_or("text").trim().to_ascii_lowercase()
}

fn is_input(node: &Node) -> bool {
    node.element_data().is_some_and(|e| &*e.name.local == "input")
}

/// Rendered and perceivable: has a non-empty layout box, is not `visibility: hidden`, and is not
/// (nearly) transparent — the same rule as the injected `tangentVisible`.
pub fn is_visible(doc: &BaseDocument, id: NodeId) -> bool {
    let Some(node) = doc.get_node(id) else { return false };
    let size = node.final_layout().size;
    if size.width <= 0.0 || size.height <= 0.0 {
        return false;
    }
    let mut cur = Some(id);
    while let Some(n) = cur.and_then(|i| doc.get_node(i)) {
        if let Some(style) = n.primary_styles() {
            if style.get_box().display.is_none() {
                return false;
            }
            if style.get_effects().opacity < 0.05 {
                return false;
            }
            if n.id == id && style.get_inherited_box().visibility != style::values::computed::Visibility::Visible {
                return false;
            }
        }
        cur = n.parent;
    }
    true
}

fn usable(node: &Node) -> bool {
    attr(node, "disabled").is_none() && attr(node, "readonly").is_none()
}

fn inputs(doc: &BaseDocument, selector: &str) -> Vec<NodeId> {
    doc.query_selector_all(selector).map(|v| v.to_vec()).unwrap_or_default()
}

/// The page's declared `<meta name="theme-color">` as opaque RGBA, honouring `media` for the
/// engine's (light) colour scheme; the last applicable declaration wins. Transparent = absent.
pub fn theme_color(doc: &BaseDocument) -> Option<[u8; 4]> {
    let mut chosen: Option<String> = None;
    for id in inputs(doc, "meta") {
        let Some(node) = doc.get_node(id) else { continue };
        if !attr(node, "name").is_some_and(|n| n.trim().eq_ignore_ascii_case("theme-color")) {
            continue;
        }
        if let Some(media) = attr(node, "media") {
            // Only prefers-color-scheme is evaluated; the engine renders in the light scheme.
            let m = media.to_ascii_lowercase();
            if m.contains("dark") || !(m.contains("light") || m.trim() == "all" || m.trim() == "screen") {
                continue;
            }
        }
        chosen = attr(node, "content").map(str::to_owned);
    }
    let raw = chosen?;
    let c = color::parse_color(raw.trim()).ok()?.to_alpha_color::<color::Srgb>().to_rgba8();
    (c.a > 0).then_some([c.r, c.g, c.b, 255])
}

fn looks_like_user_field(node: &Node) -> bool {
    let ac = attr(node, "autocomplete").unwrap_or("").to_ascii_lowercase();
    if ac.contains("username") || ac.contains("email") || input_type(node) == "email" {
        return true;
    }
    let hay = ["name", "id", "placeholder", "aria-label"]
        .iter()
        .filter_map(|a| attr(node, a))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    ["user", "email", "login", "account", "upn", "ident"].iter().any(|k| hay.contains(k))
}

fn form_of(doc: &BaseDocument, id: NodeId) -> Option<NodeId> {
    let mut cur = doc.get_node(id)?.parent;
    while let Some(n) = cur.and_then(|i| doc.get_node(i)) {
        if n.element_data().is_some_and(|e| &*e.name.local == "form") {
            return Some(n.id);
        }
        cur = n.parent;
    }
    None
}

/// Port of `LoginFieldProbe.tangentLoginFields`.
pub fn login_fields(doc: &BaseDocument) -> Option<LoginFields> {
    let password = inputs(doc, "input[type=password]").into_iter().find(|&id| {
        doc.get_node(id).is_some_and(usable) && is_visible(doc, id)
    });
    let scope = password.and_then(|pw| form_of(doc, pw));
    let candidates = match scope {
        Some(form) => doc.query_selector_all_in(form, "input").map(|v| v.to_vec()).unwrap_or_default(),
        None => inputs(doc, "input"),
    };
    let mut texty = Vec::new();
    for id in candidates {
        if Some(id) == password {
            break;
        }
        let Some(node) = doc.get_node(id) else { continue };
        if !matches!(input_type(node).as_str(), "text" | "email" | "tel") {
            continue;
        }
        if !usable(node) || !is_visible(doc, id) {
            continue;
        }
        texty.push(id);
    }
    let mut username = texty.iter().copied().find(|&id| doc.get_node(id).is_some_and(looks_like_user_field));
    match password {
        Some(pw) => {
            if username.is_none() {
                username = texty.last().copied();
            }
            Some(LoginFields { stage: LoginStage::Password, password: Some(pw), username })
        }
        None => username.map(|u| LoginFields { stage: LoginStage::Identifier, password: None, username: Some(u) }),
    }
}

/// Port of `OtpAutofill.tangentIsOtpField`.
pub fn is_otp_field(node: &Node) -> bool {
    if !is_input(node) {
        return false;
    }
    let ty = input_type(node);
    const NOT_OTP: &[&str] = &[
        "password", "checkbox", "radio", "submit", "button", "file", "hidden", "email", "url", "search",
        "color", "range", "date", "datetime-local", "month", "week", "time",
    ];
    if NOT_OTP.contains(&ty.as_str()) || !usable(node) {
        return false;
    }
    let ac = attr(node, "autocomplete").unwrap_or("").to_ascii_lowercase();
    if ac.contains("one-time-code") {
        return true;
    }
    let maxlen: i64 = attr(node, "maxlength").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let inputmode = attr(node, "inputmode").unwrap_or("").to_ascii_lowercase();
    let pattern = attr(node, "pattern").unwrap_or("");
    let numeric = ty == "tel" || ty == "number" || inputmode == "numeric" || inputmode == "tel"
        || pattern.contains("\\d") || pattern.contains("0-9");
    if maxlen == 1 && numeric {
        return true;
    }
    let hay = ["name", "id", "placeholder", "aria-label", "title", "class"]
        .iter()
        .filter_map(|a| attr(node, a))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if otp_keyword(&hay) {
        return true;
    }
    numeric && (4..=8).contains(&maxlen)
}

/// Equivalent of the JS regex
/// `(one[\s_-]*time|\botp\b|2fa|mfa|verif|passcode|pass[\s_-]*code|security[\s_-]*code|
///   auth[a-z]*[\s_-]*code|sms[\s_-]*code|confirm[a-z]*[\s_-]*code|\bcode\b|token)`.
fn otp_keyword(hay: &str) -> bool {
    let squashed: String = hay.chars().filter(|c| !matches!(c, ' ' | '_' | '-' | '\t')).collect();
    let words: Vec<&str> = hay.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    ["onetime", "2fa", "mfa", "verif", "passcode", "securitycode", "smscode", "token"].iter().any(|k| squashed.contains(k))
        || words.iter().any(|w| *w == "otp" || *w == "code")
        || ["auth", "confirm"].iter().any(|p| {
            squashed.match_indices(p).any(|(i, _)| {
                let rest = &squashed[i + p.len()..];
                let letters = rest.chars().take_while(|c| c.is_ascii_lowercase()).count();
                rest[..letters].ends_with("code") || rest[letters..].starts_with("code")
            })
        })
}

/// Visible OTP fields in document order (split single-digit boxes yield several).
pub fn otp_fields(doc: &BaseDocument) -> Vec<NodeId> {
    inputs(doc, "input")
        .into_iter()
        .filter(|&id| doc.get_node(id).is_some_and(is_otp_field) && is_visible(doc, id))
        .collect()
}
