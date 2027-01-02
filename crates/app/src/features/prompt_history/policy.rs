//! The capture preference's file, `<config>/history-capture.json`: the
//! one in the folder of the Shell the app runs, the app's own choice and
//! independent of the one the TUI's Customize keeps in `~/.pi/gentle-ai`.
//! It is read for every use, so a change applies without a restart. The
//! rules of the value are `gentle_core::prompt_history::policy`.

use std::fs;
use std::io;
use std::path::Path;

use gentle_core::prompt_history::policy::{self, Policy, Preference, Resolution};

/// What decides capture right now: the environment value, else this
/// file. The variable is read from the environment the backend runs with,
/// as the extension reads the environment of the process that runs it.
pub(super) fn resolve(config: &Path) -> Resolution {
    let environment = pi_rpc::backend().env(policy::ENV);
    resolve_with(config, environment.as_deref())
}

/// The same with the environment value given, for the tests.
pub(super) fn resolve_with(config: &Path, environment: Option<&str>) -> Resolution {
    let text = fs::read_to_string(config.join(policy::FILE));
    let file = match &text {
        Ok(text) => Preference::Text(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Preference::Missing,
        Err(_) => Preference::Unreadable,
    };
    policy::resolve(environment, file)
}

/// Save the preference, as the TUI's Customize does: through a temporary
/// file next to it that takes its place by a rename, for this user alone.
/// A malformed or unreadable preference is reported and never rewritten:
/// fix or remove the file by hand.
pub(super) fn write(config: &Path, choice: Policy) -> io::Result<()> {
    if resolve_with(config, None).malformed {
        return Err(io::Error::other(format!(
            "{} is malformed or unreadable; it is left as it is",
            config.join(policy::FILE).display()
        )));
    }
    super::replace_private(
        &config.join(policy::FILE),
        &policy::serialize_preference(choice),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::prompt_history::policy::{Policy, Source};
    use std::path::PathBuf;

    fn config(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("gs-history-policy-{name}-{}", std::process::id()))
    }

    #[test]
    fn the_switch_writes_the_launchers_file_only() {
        let base = config("launchers-only");
        let _ = fs::remove_dir_all(&base);
        let launcher = base.join("gentle-ai");
        let other = base.join("pi-gentle-ai");

        write(&launcher, Policy::On).unwrap();

        assert_eq!(
            fs::read_to_string(launcher.join(policy::FILE)).unwrap(),
            policy::serialize_preference(Policy::On),
            "a missing file is created in the launcher's folder"
        );
        assert!(!other.exists(), "no other folder is written");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_missing_preference_is_off_by_default() {
        let dir = config("missing");
        let _ = fs::remove_dir_all(&dir);
        let resolution = resolve_with(&dir, None);
        assert!(!resolution.enabled);
        assert_eq!(resolution.source, Source::Default);
        assert!(!resolution.malformed);
    }

    #[test]
    fn a_saved_preference_decides_unless_the_environment_overrides_it() {
        let dir = config("saved");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(policy::FILE),
            policy::serialize_preference(Policy::On),
        )
        .unwrap();
        assert!(resolve_with(&dir, None).enabled);
        let overridden = resolve_with(&dir, Some("0"));
        assert!(!overridden.enabled);
        assert_eq!(overridden.source, Source::Environment);
        assert_eq!(
            overridden.preference,
            Policy::On,
            "the file is still reported"
        );
        fs::write(
            dir.join(policy::FILE),
            policy::serialize_preference(Policy::Off),
        )
        .unwrap();
        assert!(!resolve_with(&dir, None).enabled);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_read_outside_the_panel_copies_nothing() {
        let base = config("sync-plain");
        let _ = fs::remove_dir_all(&base);
        let from = base.join("leading");
        let to = base.join("copy");
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        fs::write(
            from.join(policy::FILE),
            policy::serialize_preference(Policy::On),
        )
        .unwrap();
        fs::write(to.join(policy::FILE), OFF_FILE).unwrap();

        // What compaction and the settings screen read: the copy, as it is.
        let seen = resolve_with(&to, None);

        assert!(!seen.enabled);
        assert_eq!(
            fs::read_to_string(to.join(policy::FILE)).unwrap(),
            OFF_FILE,
            "the leading file is not copied"
        );
        fs::remove_dir_all(&base).unwrap();
    }

    /// The same test again in a process whose homes are a scratch folder,
    /// as the layout tests do: `panel_setting` and `set_enabled` read the
    /// homes the launcher resolves. True once the child has run.
    fn isolated(name: &str) -> bool {
        const MARKER: &str = "GPUI_HISTORY_POLICY_TEST_CHILD";
        if std::env::var(MARKER).ok().as_deref() == Some(name) {
            return false;
        }
        // Windows refuses `::` in a file name, so the test's path is flattened.
        let flat: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let root =
            std::env::temp_dir().join(format!("gs-history-isolated-{flat}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.arg(name).arg("--exact").arg("--nocapture");
        for key in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "GENTLE_SHELL_GPUI_DATA_DIR",
            "PI_CODING_AGENT_DIR",
            "GENTLE_SHELL_USER_PI_HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
        ] {
            command.env(key, root.join(key));
        }
        // No home of its own: the isolated agent folder is the default.
        command
            .env_remove("GENTLE_SHELL_HOME")
            .env_remove("GENTLE_PI_CONFIG_HOME")
            .env("GENTLE_SHELL_CONFIG", root.join("config.json"))
            .env("GENTLE_SHELL_ARGS", "")
            .env("TMPDIR", &root)
            .env(MARKER, name)
            .current_dir(&root);
        let output = command.output().expect("run the isolated history test");
        let _ = fs::remove_dir_all(&root);
        assert!(
            output.status.success(),
            "the isolated history test failed: {}\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        true
    }

    /// Where the child process's launcher keeps the preference: beside the
    /// isolated agent folder, as a first run resolves it, with nothing set.
    fn launcher_config() -> PathBuf {
        home().join(".gentle-shell").join("gentle-ai")
    }

    /// The child process's scratch home.
    fn home() -> PathBuf {
        PathBuf::from(std::env::var_os("HOME").unwrap())
    }

    /// Where the extension's own rule keeps the preference in the child
    /// process: `~/.pi/gentle-ai` under its scratch home.
    fn leading_config() -> PathBuf {
        home().join(".pi").join("gentle-ai")
    }

    /// The preference as the child process finds it: `launcher` in the
    /// launcher's folder, `leading` in the extension's (`None`: no file).
    /// Returns both files.
    fn homes(launcher: &str, leading: Option<&str>) -> (PathBuf, PathBuf) {
        let launcher_file = super::super::preference_file();
        assert_eq!(
            launcher_file.parent(),
            Some(launcher_config().as_path()),
            "the app resolves the launcher's folder"
        );
        let leading_file = leading_config().join(policy::FILE);
        assert_ne!(
            launcher_file.parent(),
            Some(leading_config().as_path()),
            "the two folders differ, as on a computer with both installed"
        );
        fs::create_dir_all(launcher_file.parent().unwrap()).unwrap();
        fs::write(&launcher_file, launcher).unwrap();
        if let Some(leading) = leading {
            fs::create_dir_all(leading_config()).unwrap();
            fs::write(&leading_file, leading).unwrap();
        }
        (launcher_file, leading_file)
    }

    const OFF_FILE: &str = r#"{"schema":"gentle-pi.history-capture/v1","policy":"off"}"#;
    /// `on` without the trailing newline a write adds: a file that says
    /// the same as the written one with other bytes.
    const ON_FILE: &str = r#"{"schema":"gentle-pi.history-capture/v1","policy":"on"}"#;

    #[test]
    fn the_panel_reads_the_launchers_file_and_leaves_the_leading_one_alone() {
        if isolated(
            "features::prompt_history::policy::tests::the_panel_reads_the_launchers_file_and_leaves_the_leading_one_alone",
        ) {
            return;
        }
        let (launcher, leading) = homes(OFF_FILE, Some(ON_FILE));

        let panel = super::super::panel_setting();
        let setting = super::super::setting();

        assert!(!panel.enabled, "the launcher's file decides the panel");
        assert_eq!(panel.preference, Policy::Off);
        assert!(!setting.enabled, "and the settings screen");
        assert_eq!(
            fs::read_to_string(&launcher).unwrap(),
            OFF_FILE,
            "a read never writes the launcher's file"
        );
        assert_eq!(
            fs::read_to_string(&leading).unwrap(),
            ON_FILE,
            "nor the leading one"
        );
    }

    #[test]
    fn the_switch_changes_the_launchers_file_only() {
        if isolated(
            "features::prompt_history::policy::tests::the_switch_changes_the_launchers_file_only",
        ) {
            return;
        }
        let (launcher, leading) = homes(OFF_FILE, Some(ON_FILE));

        super::super::set_enabled(true).unwrap();

        assert_eq!(
            fs::read_to_string(&launcher).unwrap(),
            policy::serialize_preference(Policy::On),
            "the launcher's file says the new choice"
        );
        assert!(super::super::panel_setting().enabled);
        assert!(super::super::setting().enabled);
        assert_eq!(
            fs::read_to_string(&leading).unwrap(),
            ON_FILE,
            "the leading file keeps its bytes"
        );

        super::super::set_enabled(false).unwrap();

        assert_eq!(
            fs::read_to_string(&launcher).unwrap(),
            policy::serialize_preference(Policy::Off)
        );
        assert!(!super::super::setting().enabled);
        assert_eq!(
            fs::read_to_string(&leading).unwrap(),
            ON_FILE,
            "the leading file keeps its bytes"
        );
    }

    #[test]
    fn a_read_creates_no_leading_file() {
        if isolated("features::prompt_history::policy::tests::a_read_creates_no_leading_file") {
            return;
        }
        let (launcher, leading) = homes(policy::serialize_preference(Policy::Off).as_str(), None);

        let panel = super::super::panel_setting();
        super::super::set_enabled(true).unwrap();

        assert!(!panel.enabled);
        assert!(!leading.exists(), "the leading file is never created");
        assert!(!leading_config().exists(), "nor its folder");
        assert!(launcher.exists());
    }

    #[test]
    fn a_file_that_cannot_be_read_fails_closed_as_malformed() {
        let dir = config("unreadable");
        fs::create_dir_all(dir.join(policy::FILE)).unwrap();
        let resolution = resolve_with(&dir, None);
        assert!(!resolution.enabled);
        assert!(resolution.malformed);
        assert_eq!(resolution.source, Source::File);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_writes_the_preference_the_tuis_way() {
        let dir = config("saved-by-switch");
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join(policy::FILE);

        write(&dir, Policy::On).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            policy::serialize_preference(Policy::On)
        );
        assert!(resolve_with(&dir, None).enabled);
        #[cfg(unix)]
        assert_mode_600(&path);

        write(&dir, Policy::Off).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            policy::serialize_preference(Policy::Off)
        );
        assert!(!resolve_with(&dir, None).enabled);
        #[cfg(unix)]
        assert_mode_600(&path);

        let mut left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec![policy::FILE.to_string()],
            "the temporary file took the name of the preference; none is left"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_creates_a_missing_preference_folder() {
        let base = config("fresh");
        let _ = fs::remove_dir_all(&base);
        let dir = base.join("gentle-ai");
        write(&dir, Policy::On).unwrap();
        assert!(resolve_with(&dir, None).enabled);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_malformed_preference_is_reported_and_never_rewritten() {
        let dir = config("malformed");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(policy::FILE);
        fs::write(&path, "{not the preference").unwrap();
        let before = fs::read(&path).unwrap();

        let error = write(&dir, Policy::On).unwrap_err();

        assert!(error.to_string().contains(policy::FILE), "{error}");
        assert_eq!(
            fs::read(&path).unwrap(),
            before,
            "the file is left as it is"
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    fn assert_mode_600(path: &Path) {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
