//! Demo mode: the speak window with services that call no server and play nothing, saving to a
//! settings file in a temporary folder, for recordings. Built only with the `demo` feature; the
//! shipped `speak` never contains it.

use super::services::{
    STEP_GENERATE, STEP_SAVE, Services, generate_failed, post, save_failed, saved,
};
use super::state::{Input, SpeakState};
use crate::config::{SPEECH_PATH, SpeakConfig};
use common_audio::Clip;
use rune::AppHandle;
use std::env::VarError;
use std::path::PathBuf;
use std::time::Duration;
use tokio::runtime::Handle;

/// The environment variable naming the scenario (argv belongs to Rune's agent flags).
pub const SCENARIO_VARIABLE: &str = "SPEAK_DEMO";
/// The speech server the `configured` scenario names. `.example` is reserved by RFC 2606, so
/// the name reaches nothing and reads as made up.
pub const DEMO_SERVER: &str = "http://speech.example:10157";
/// How long a demo request takes before its clip arrives.
const GENERATE_DELAY: Duration = Duration::from_millis(800);

/// What the demo window starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// No settings yet: the first run, which opens on Settings.
    FirstRun,
    /// Settings naming [`DEMO_SERVER`]: the window opens on Compose.
    Configured,
}

impl Scenario {
    const NAMES: [(&'static str, Scenario); 2] = [
        ("first-run", Self::FirstRun),
        ("configured", Self::Configured),
    ];

    /// The scenario named `name`.
    ///
    /// # Errors
    /// An unknown name returns the list of valid ones.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, scenario)| *scenario)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::NAMES.iter().map(|(known, _)| *known).collect();
                format!(
                    "Unknown {SCENARIO_VARIABLE} scenario '{name}'. Valid scenarios: {}",
                    names.join(", ")
                )
            })
    }

    /// The scenario that `value`, a lookup of [`SCENARIO_VARIABLE`], names: `first-run` when
    /// the variable is unset.
    ///
    /// # Errors
    /// An unknown or non-UTF-8 value returns the list of valid names.
    pub fn from_lookup(value: Result<String, VarError>) -> Result<Self, String> {
        match value {
            Ok(name) => Self::parse(&name),
            Err(VarError::NotPresent) => Ok(Self::FirstRun),
            Err(VarError::NotUnicode(_)) => Self::parse("<not UTF-8>"),
        }
    }

    /// The settings the window starts with.
    pub fn config(self) -> Option<SpeakConfig> {
        match self {
            Self::FirstRun => None,
            Self::Configured => Some(SpeakConfig {
                url: format!("{DEMO_SERVER}{SPEECH_PATH}"),
                ..SpeakConfig::default()
            }),
        }
    }
}

/// Services that call no server: `generate` answers with its clip after a short wait, `play`
/// plays nothing, and `save` writes the settings file it is given.
pub struct DemoServices {
    handle: AppHandle<SpeakState>,
    rt: Handle,
    clip: Clip,
}

impl DemoServices {
    /// Services posting to `handle`, running their work on `rt`, and answering every request
    /// to speak with `clip`.
    pub fn new(handle: AppHandle<SpeakState>, rt: Handle, clip: Clip) -> Self {
        Self { handle, rt, clip }
    }
}

impl Services for DemoServices {
    fn generate(&self, _config: SpeakConfig, _text: String) {
        let clip = self.clip.clone();
        post(
            &self.handle,
            &self.rt,
            async move {
                tokio::time::sleep(GENERATE_DELAY).await;
                Input::Generated(Ok(clip))
            },
            STEP_GENERATE,
            generate_failed,
        );
    }

    /// Plays nothing: a headless recording has no sound device, and its GIF has no sound.
    fn play(&self, _clip: Clip) {}

    fn save(&self, config: SpeakConfig, path: PathBuf) {
        post(
            &self.handle,
            &self.rt,
            saved(config, path),
            STEP_SAVE,
            save_failed,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use std::ffi::OsString;

    #[cfg(windows)]
    fn not_unicode() -> OsString {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&[0xD800])
    }

    #[cfg(unix)]
    fn not_unicode() -> OsString {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(vec![0xFF])
    }

    #[rstest]
    #[case::first_run("first-run", Scenario::FirstRun)]
    #[case::configured("configured", Scenario::Configured)]
    fn each_scenario_name_parses(#[case] name: &str, #[case] expected: Scenario) {
        assert_eq!(Scenario::parse(name), Ok(expected));
    }

    #[test]
    fn an_unknown_name_lists_the_valid_ones() {
        let error = Scenario::parse("nope").unwrap_err();

        assert!(error.contains("'nope'"), "{error}");
        assert!(error.contains("first-run, configured"), "{error}");
    }

    #[test]
    fn an_unset_variable_means_the_first_run() {
        let scenario = Scenario::from_lookup(Err(VarError::NotPresent));

        assert_eq!(scenario, Ok(Scenario::FirstRun));
    }

    #[test]
    fn a_set_variable_names_its_scenario() {
        let scenario = Scenario::from_lookup(Ok("configured".to_owned()));

        assert_eq!(scenario, Ok(Scenario::Configured));
    }

    #[test]
    fn a_value_that_is_not_utf8_lists_the_valid_names() {
        let error = Scenario::from_lookup(Err(VarError::NotUnicode(not_unicode()))).unwrap_err();

        assert!(error.contains("first-run, configured"), "{error}");
    }

    #[test]
    fn the_first_run_starts_with_no_settings() {
        assert_eq!(Scenario::FirstRun.config(), None);
    }

    #[test]
    fn the_configured_scenario_names_the_demo_server() {
        let config = Scenario::Configured.config().unwrap();

        assert_eq!(config.url, "http://speech.example:10157/v1/audio/speech");
    }
}
