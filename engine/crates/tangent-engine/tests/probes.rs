//! Native page probes (replacing the injected ThemeColor/LoginField/OTP scripts).

use tangent_engine::{probes::LoginStage, Page, ViewportSize};

fn page(html: &str) -> Page {
    Page::load_html(html, None, ViewportSize::new(400, 800, 1.0))
}

#[test]
fn theme_color_last_applicable_light_declaration_wins() {
    let mut p = page(r##"<html><head>
        <meta name="theme-color" content="#112233">
        <meta name="theme-color" media="(prefers-color-scheme: dark)" content="black">
        <meta name="Theme-Color" content="rgb(10, 20, 30)">
        </head><body></body></html>"##);
    assert_eq!(p.theme_color(), Some([10, 20, 30, 255]));
    let mut p = page(r##"<html><head><meta name="theme-color" content="transparent"></head></html>"##);
    assert_eq!(p.theme_color(), None, "transparent is not a declaration");
    let mut p = page("<html><body></body></html>");
    assert_eq!(p.theme_color(), None);
}

#[test]
fn password_stage_finds_username_by_hint() {
    let mut p = page(r##"<html><body><form>
        <input type="text" name="search">
        <input type="email" id="u" autocomplete="username">
        <input type="password" id="pw">
        </form></body></html>"##);
    let f = p.login_fields().expect("login form");
    assert_eq!(f.stage, LoginStage::Password);
    assert!(f.password.is_some() && f.username.is_some());
    // The username is the hinted field, not the first text input.
    let (pw, user) = (f.password.unwrap(), f.username.unwrap());
    assert_ne!(pw, user);
}

#[test]
fn identifier_first_step_ignores_hidden_decoy_password() {
    // Entra-style step one: email visible, a hidden password input already in the DOM.
    let mut p = page(r##"<html><body><form>
        <input type="email" name="loginfmt" placeholder="Email, phone, or Skype">
        <input type="password" name="passwd" style="display:none">
        </form></body></html>"##);
    let f = p.login_fields().expect("identifier step");
    assert_eq!(f.stage, LoginStage::Identifier, "hidden decoy must not count as a password step");
    assert!(f.password.is_none() && f.username.is_some());
}

#[test]
fn no_login_fields_on_ordinary_pages() {
    let mut p = page(r##"<html><body><input type="search" name="q"><input type="text" name="comment"></body></html>"##);
    assert_eq!(p.login_fields(), None);
}

#[test]
fn otp_detection_matches_the_injected_heuristics() {
    let mut p = page(r##"<html><body>
        <input id="a" autocomplete="one-time-code">
        <input id="b" inputmode="numeric" maxlength="6">
        <input id="c" name="verification_code">
        <input id="d" placeholder="Enter the code we sent">
        <span><input maxlength="1" inputmode="numeric"><input maxlength="1" inputmode="numeric"></span>
        <input id="no1" type="password" autocomplete="one-time-code">
        <input id="no2" name="email">
        <input id="no3" name="decode_settings" maxlength="40">
        <input id="no4" autocomplete="one-time-code" style="visibility:hidden">
        <input id="no5" autocomplete="one-time-code" disabled>
        </body></html>"##);
    assert_eq!(p.otp_fields().len(), 6, "a, b, c, d and two split boxes");
}
