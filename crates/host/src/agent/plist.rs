//! The LaunchAgent's property list.

use std::path::Path;

/// Runs `program` with `args` in the user's GUI session at every login and
/// again whenever it exits, with its output going to `log`.
pub fn render(label: &str, program: &Path, args: &[String], log: &Path) -> String {
    let arguments: String = std::iter::once(program.to_string_lossy().into_owned())
        .chain(args.iter().cloned())
        .map(|arg| format!("    <string>{}</string>\n", escape(&arg)))
        .collect();
    let (label, log) = (escape(label), escape(&log.to_string_lossy()));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key>
  <array>
{arguments}  </array>
  <key>AssociatedBundleIdentifiers</key><string>{label}</string>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
  <key>ProcessType</key><string>Interactive</string>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ThrottleInterval</key><integer>5</integer>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_comes_first_and_text_is_escaped() {
        let program = Path::new("/Users/a b/Applications/MacRemoteHost.app/Contents/MacOS/macremote-host");
        let args = ["--verbose".to_string(), "--socket".to_string(), "/tmp/<&>".to_string()];
        let plist = render("dev.macremote.host", program, &args, Path::new("/Users/a b/Library/Logs/x.log"));
        let expected = "  <array>\n    <string>/Users/a b/Applications/MacRemoteHost.app/Contents/MacOS/macremote-host\
                        </string>\n    <string>--verbose</string>\n    <string>--socket</string>\n    \
                        <string>/tmp/&lt;&amp;&gt;</string>\n  </array>";
        assert!(plist.contains(expected), "{plist}");
        assert!(plist.contains("<key>StandardErrorPath</key><string>/Users/a b/Library/Logs/x.log</string>"));
    }

    #[test]
    fn it_reads_as_a_property_list() {
        let plist = render("dev.macremote.host", Path::new("/bin/echo"), &["hi".into()], Path::new("/tmp/log"));
        let file = std::env::temp_dir().join(format!("mr-plist-{}.plist", std::process::id()));
        std::fs::write(&file, plist).unwrap();
        let lint = std::process::Command::new("/usr/bin/plutil").arg("-lint").arg(&file).output().unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(lint.status.success(), "{}", String::from_utf8_lossy(&lint.stdout));
    }
}
