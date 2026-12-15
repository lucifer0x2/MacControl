//! The apps whose windows are never offered, all in one place. A bundle
//! identifier here also stands for everything below it, so `com.example.vault`
//! covers `com.example.vault.helper`. Case does not matter, as to macOS.

/// MacControl's own apps: a picture of the picture, or of the host itself.
const OURS: &[&str] = &["dev.macremote"];

/// Parts of macOS that are no documents of the user's. Most are no regular apps
/// either; this holds also when one of them becomes one for a while.
const SYSTEM: &[&str] = &[
    "com.apple.controlcenter",
    "com.apple.coreservices.uiagent",
    "com.apple.dock",
    "com.apple.LocalAuthentication",
    "com.apple.loginwindow",
    "com.apple.notificationcenterui",
    "com.apple.screencaptureui",
    "com.apple.SecurityAgent",
    "com.apple.Siri",
    "com.apple.Spotlight",
    "com.apple.systemuiserver",
    "com.apple.TextInputMenuAgent",
    "com.apple.UserNotificationCenter",
    "com.apple.wallpaper",
    "com.apple.WindowManager",
    "com.apple.WindowServer",
];

/// Apps that show passwords or codes to sign in with.
const SECRETS: &[&str] = &[
    "com.apple.keychainaccess",
    "com.apple.Passwords",
    "app.bramble.desktop",
    "app.elpass",
    "app.rowel.desktop",
    "com.1password",
    "com.agilebits", // 1Password up to 7
    "com.artemchep.keyguard",
    "com.bitwarden.desktop",
    "com.dashlane",
    "com.dswiss.securesafe",
    "com.hicknhacksoftware.MacPass",
    "com.jumpcloud.pwm",
    "com.keepassium",
    "com.keepersecurity",
    "com.lastpass",
    "com.markmcguill.strongbox",
    "com.nordsec.nordpass",
    "com.safeincloud",
    "com.sibersystems", // RoboForm
    "com.yubico.yubioath",
    "in.sinew", // Enpass
    "io.ente.auth",
    "me.proton.pass",
    "net.antelle.keeweb",
    "org.keepassx",
    "org.keepassxc",
    "org.qtpass",
    "org.ijhack.QtPass",
    "pw.buttercup",
];

/// Whether an app with this bundle identifier is one of those.
pub fn is_excluded(bundle_id: &str) -> bool {
    [OURS, SYSTEM, SECRETS].into_iter().flatten().any(|listed| covers(listed, bundle_id))
}

fn covers(listed: &str, bundle_id: &str) -> bool {
    let (Some(start), Some(rest)) = (bundle_id.get(..listed.len()), bundle_id.get(listed.len()..)) else {
        return false;
    };
    start.eq_ignore_ascii_case(listed) && (rest.is_empty() || rest.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ours_the_system_and_password_managers_are_left_out() {
        for id in [
            "dev.macremote.host",
            "dev.macremote.viewer",
            "dev.macremote.viewer.window",
            "com.apple.dock",
            "com.apple.controlcenter",
            "com.apple.notificationcenterui",
            "com.apple.loginwindow",
            "com.apple.SecurityAgent",
            "com.apple.LocalAuthentication.UIAgent",
            "com.apple.keychainaccess",
            "com.apple.Passwords",
            "com.1password.1password",
            "com.agilebits.onepassword7",
            "com.bitwarden.desktop",
            "org.keepassxc.keepassxc",
            "com.lastpass.lastpassmacdesktop",
            "com.dashlane.dashlanephonefinal",
            "in.sinew.Enpass-Desktop",
            "me.proton.pass.electron",
            "com.nordsec.nordpass",
        ] {
            assert!(is_excluded(id), "{id}");
            assert!(is_excluded(&id.to_uppercase()), "{id} in capitals");
        }
    }

    #[test]
    fn other_apps_are_offered_also_with_a_similar_name() {
        for id in [
            "com.apple.TextEdit",
            "com.apple.finder",
            "com.apple.dockyard",
            "com.apple",
            "dev.macremoted.other",
            "com.1passwordlike.app",
            "",
            "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
        ] {
            assert!(!is_excluded(id), "{id}");
        }
    }
}
