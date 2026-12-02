//! Portable settings stored beside the executable.

use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SETTINGS_VERSION: &str = "1";
const SETTINGS_FILE_NAME: &str = "CustomFileSearchTool.settings.txt";

pub(crate) fn settings_file_path(executable_directory: &Path) -> PathBuf {
    executable_directory.join(SETTINGS_FILE_NAME)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PortableSettings {
    remember_folder: bool,
    folder: Option<PathBuf>,
    match_paths: bool,
}

impl PortableSettings {
    pub(crate) fn new(remember_folder: bool, folder: Option<PathBuf>) -> Self {
        Self {
            remember_folder,
            folder,
            match_paths: false,
        }
    }

    pub(crate) fn default_for(executable_directory: &Path) -> Self {
        Self::new(true, Some(executable_directory.to_path_buf()))
    }

    pub(crate) fn remember_folder(&self) -> bool {
        self.remember_folder
    }

    pub(crate) fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub(crate) fn match_paths(&self) -> bool {
        self.match_paths
    }

    pub(crate) fn set_remember_folder(&mut self, remember_folder: bool) {
        self.remember_folder = remember_folder;
    }

    pub(crate) fn set_folder(&mut self, folder: &Path) {
        self.folder = Some(folder.to_path_buf());
    }

    pub(crate) fn set_match_paths(&mut self, match_paths: bool) {
        self.match_paths = match_paths;
    }

    pub(crate) fn parse(text: &str) -> Result<Self, SettingsParseError> {
        let mut version = None;
        let mut remember_folder = None;
        let mut folder = None;
        let mut match_paths = false;

        for raw_line in text.lines() {
            let line = raw_line.trim_end_matches('\r');
            if line.trim().is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(SettingsParseError::new("settings lines must use key=value"));
            };
            match key {
                "version" => version = Some(value),
                "remember_folder" => {
                    remember_folder = Some(value.parse::<bool>().map_err(|_| {
                        SettingsParseError::new("remember_folder must be true or false")
                    })?);
                }
                "match_paths" => {
                    match_paths = value.parse::<bool>().map_err(|_| {
                        SettingsParseError::new("match_paths must be true or false")
                    })?;
                }
                "folder" if !value.is_empty() => folder = Some(PathBuf::from(value)),
                "folder" => folder = None,
                _ => {}
            }
        }

        if version != Some(SETTINGS_VERSION) {
            return Err(SettingsParseError::new(
                "unsupported or missing settings version",
            ));
        }
        let remember_folder =
            remember_folder.ok_or_else(|| SettingsParseError::new("remember_folder is missing"))?;

        Ok(Self {
            remember_folder,
            folder,
            match_paths,
        })
    }

    pub(crate) fn to_text(&self) -> String {
        let folder = self
            .folder
            .as_deref()
            .map_or_else(String::new, |path| path.to_string_lossy().into_owned());
        format!(
            "version={SETTINGS_VERSION}\nremember_folder={}\nmatch_paths={}\nfolder={folder}\n",
            self.remember_folder, self.match_paths
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SettingsParseError {
    message: &'static str,
}

impl SettingsParseError {
    fn new(message: &'static str) -> Self {
        Self { message }
    }
}

impl fmt::Display for SettingsParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message)
    }
}

impl Error for SettingsParseError {}

#[derive(Debug)]
pub(crate) enum SettingsLoadError {
    Read {
        path: PathBuf,
        source: io::Error,
    },
    Parse {
        path: PathBuf,
        source: SettingsParseError,
    },
}

impl fmt::Display for SettingsLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(formatter, "Could not read {}: {source}", path.display())
            }
            Self::Parse { path, source } => {
                write!(formatter, "Could not parse {}: {source}", path.display())
            }
        }
    }
}

impl Error for SettingsLoadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
        }
    }
}

pub(crate) fn load(path: &Path) -> Result<Option<PortableSettings>, SettingsLoadError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(SettingsLoadError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    PortableSettings::parse(&text)
        .map(Some)
        .map_err(|source| SettingsLoadError::Parse {
            path: path.to_path_buf(),
            source,
        })
}

#[derive(Debug)]
pub(crate) struct SettingsWriteError {
    path: PathBuf,
    source: io::Error,
}

impl fmt::Display for SettingsWriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Could not write {}: {}",
            self.path.display(),
            self.source
        )
    }
}

impl Error for SettingsWriteError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.source)
    }
}

pub(crate) fn save(path: &Path, settings: &PortableSettings) -> Result<(), SettingsWriteError> {
    fs::write(path, settings.to_text()).map_err(|source| SettingsWriteError {
        path: path.to_path_buf(),
        source,
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StartupDirectory {
    directory: PathBuf,
    unavailable_remembered_folder: Option<PathBuf>,
}

impl StartupDirectory {
    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }

    pub(crate) fn unavailable_remembered_folder(&self) -> Option<&Path> {
        self.unavailable_remembered_folder.as_deref()
    }
}

pub(crate) fn resolve_startup_directory(
    executable_directory: &Path,
    settings: &PortableSettings,
) -> StartupDirectory {
    if settings.remember_folder()
        && let Some(folder) = settings.folder()
    {
        if folder.is_dir() {
            return StartupDirectory {
                directory: folder.to_path_buf(),
                unavailable_remembered_folder: None,
            };
        }
        return StartupDirectory {
            directory: executable_directory.to_path_buf(),
            unavailable_remembered_folder: Some(folder.to_path_buf()),
        };
    }

    StartupDirectory {
        directory: executable_directory.to_path_buf(),
        unavailable_remembered_folder: None,
    }
}

pub(crate) struct InitializedSettings {
    pub(crate) settings_file: PathBuf,
    pub(crate) settings: PortableSettings,
    pub(crate) search_directory: PathBuf,
    pub(crate) temporary_fallback: bool,
    pub(crate) warnings: Vec<String>,
}

pub(crate) fn initialize(executable_directory: &Path) -> InitializedSettings {
    let settings_file = settings_file_path(executable_directory);
    let mut warnings = Vec::new();
    let settings = match load(&settings_file) {
        Ok(Some(settings)) => settings,
        Ok(None) => {
            let settings = PortableSettings::default_for(executable_directory);
            if let Err(error) = save(&settings_file, &settings) {
                warnings.push(format!(
                    "Portable settings are session-only because {error}"
                ));
            }
            settings
        }
        Err(error) => {
            warnings.push(format!("Portable settings were reset because {error}"));
            let settings = PortableSettings::default_for(executable_directory);
            if let Err(write_error) = save(&settings_file, &settings) {
                warnings.push(format!(
                    "Portable settings are session-only because {write_error}"
                ));
            }
            settings
        }
    };

    let startup = resolve_startup_directory(executable_directory, &settings);
    let temporary_fallback = startup.unavailable_remembered_folder().is_some();
    if let Some(folder) = startup.unavailable_remembered_folder() {
        warnings.push(format!(
            "Remembered folder {} is unavailable. Searching beside the app for this session.",
            folder.display()
        ));
    }

    InitializedSettings {
        settings_file,
        settings,
        search_directory: startup.directory().to_path_buf(),
        temporary_fallback,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PortableSettings, initialize, load, resolve_startup_directory, save, settings_file_path,
    };
    use std::path::Path;

    #[test]
    fn first_launch_defaults_to_remembering_the_executable_directory() {
        let executable_directory = Path::new(r"E:\Portable Media");

        let settings = PortableSettings::default_for(executable_directory);

        assert!(settings.remember_folder());
        assert!(!settings.match_paths());
        assert_eq!(settings.folder(), Some(executable_directory));
    }

    #[test]
    fn text_round_trip_preserves_unicode_spaces_equals_and_match_paths()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = Path::new(r"E:\Média Library\DJ=Sets");
        let mut original = PortableSettings::new(true, Some(folder.to_path_buf()));
        original.set_match_paths(true);

        let parsed = PortableSettings::parse(&original.to_text())?;

        assert_eq!(parsed, original);
        Ok(())
    }

    #[test]
    fn parser_ignores_blank_lines_and_defaults_missing_match_paths()
    -> Result<(), Box<dyn std::error::Error>> {
        let parsed =
            PortableSettings::parse("\nversion=1\n\nremember_folder=true\nfolder=E:\\Music\n\n")?;

        assert!(parsed.remember_folder());
        assert!(!parsed.match_paths());
        assert_eq!(parsed.folder(), Some(Path::new(r"E:\Music")));
        Ok(())
    }

    #[test]
    fn missing_settings_file_is_reported_as_first_launch() -> Result<(), Box<dyn std::error::Error>>
    {
        let temporary = tempfile::tempdir()?;
        let missing_file = temporary.path().join("missing-settings.txt");

        assert_eq!(load(&missing_file)?, None);
        Ok(())
    }

    #[test]
    fn saved_settings_load_back_from_disk() -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let settings_file = temporary.path().join("settings.txt");
        let expected =
            PortableSettings::new(false, Some(temporary.path().join("Média Library=One")));

        save(&settings_file, &expected)?;

        assert_eq!(load(&settings_file)?, Some(expected));
        Ok(())
    }

    #[test]
    fn unavailable_remembered_folder_falls_back_without_forgetting_it()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let unavailable = temporary.path().join("disconnected-drive");
        let settings = PortableSettings::new(true, Some(unavailable.clone()));

        let startup = resolve_startup_directory(temporary.path(), &settings);

        assert_eq!(startup.directory(), temporary.path());
        assert_eq!(
            startup.unavailable_remembered_folder(),
            Some(unavailable.as_path())
        );
        assert_eq!(settings.folder(), Some(unavailable.as_path()));
        Ok(())
    }

    #[test]
    fn settings_file_lives_beside_the_executable() {
        let executable_directory = Path::new(r"F:\Movies");

        assert_eq!(
            settings_file_path(executable_directory),
            executable_directory.join("CustomFileSearchTool.settings.txt")
        );
    }

    #[test]
    fn disabled_remembering_uses_the_executable_directory() -> Result<(), Box<dyn std::error::Error>>
    {
        let temporary = tempfile::tempdir()?;
        let remembered = temporary.path().join("remembered");
        std::fs::create_dir(&remembered)?;
        let settings = PortableSettings::new(false, Some(remembered));

        let startup = resolve_startup_directory(temporary.path(), &settings);

        assert_eq!(startup.directory(), temporary.path());
        assert_eq!(startup.unavailable_remembered_folder(), None);
        Ok(())
    }

    #[test]
    fn available_remembered_folder_is_used() -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let remembered = temporary.path().join("remembered");
        std::fs::create_dir(&remembered)?;
        let settings = PortableSettings::new(true, Some(remembered.clone()));

        let startup = resolve_startup_directory(temporary.path(), &settings);

        assert_eq!(startup.directory(), remembered);
        assert_eq!(startup.unavailable_remembered_folder(), None);
        Ok(())
    }

    #[test]
    fn malformed_and_unsupported_settings_are_rejected() {
        assert!(
            PortableSettings::parse("version=1\nremember_folder=maybe\nfolder=C:\\\n").is_err()
        );
        assert!(PortableSettings::parse("version=2\nremember_folder=true\nfolder=C:\\\n").is_err());
        assert!(PortableSettings::parse("remember_folder=true\nfolder=C:\\\n").is_err());
        assert!(
            PortableSettings::parse("version=1\nremember_folder=true\nmatch_paths=nope\n").is_err()
        );
    }

    #[test]
    fn preferences_can_toggle_and_remember_a_validated_directory() {
        let mut settings = PortableSettings::new(false, None);
        let folder = Path::new(r"E:\New Library");

        settings.set_remember_folder(true);
        settings.set_folder(folder);
        settings.set_match_paths(true);

        assert!(settings.remember_folder());
        assert!(settings.match_paths());
        assert_eq!(settings.folder(), Some(folder));
    }

    #[test]
    fn initialization_creates_first_launch_settings_and_selects_executable_directory()
    -> Result<(), Box<dyn std::error::Error>> {
        let executable_directory = tempfile::tempdir()?;

        let initialized = initialize(executable_directory.path());

        assert_eq!(initialized.search_directory, executable_directory.path());
        assert!(initialized.settings.remember_folder());
        assert!(initialized.warnings.is_empty());
        assert_eq!(
            load(&initialized.settings_file)?,
            Some(initialized.settings.clone())
        );
        Ok(())
    }

    #[test]
    fn initialization_resets_malformed_settings_with_a_warning()
    -> Result<(), Box<dyn std::error::Error>> {
        let executable_directory = tempfile::tempdir()?;
        let settings_file = settings_file_path(executable_directory.path());
        std::fs::write(&settings_file, "not valid settings")?;

        let initialized = initialize(executable_directory.path());

        assert_eq!(initialized.search_directory, executable_directory.path());
        assert!(initialized.settings.remember_folder());
        assert!(!initialized.warnings.is_empty());
        assert_eq!(load(&settings_file)?, Some(initialized.settings));
        Ok(())
    }

    #[test]
    fn initialization_preserves_an_unavailable_remembered_folder()
    -> Result<(), Box<dyn std::error::Error>> {
        let executable_directory = tempfile::tempdir()?;
        let unavailable = executable_directory.path().join("missing-library");
        let settings_file = settings_file_path(executable_directory.path());
        let saved = PortableSettings::new(true, Some(unavailable.clone()));
        save(&settings_file, &saved)?;

        let initialized = initialize(executable_directory.path());

        assert_eq!(initialized.search_directory, executable_directory.path());
        assert_eq!(initialized.settings.folder(), Some(unavailable.as_path()));
        assert!(!initialized.warnings.is_empty());
        assert_eq!(load(&settings_file)?, Some(saved));
        Ok(())
    }

    #[test]
    fn initialization_remains_usable_when_settings_cannot_be_written()
    -> Result<(), Box<dyn std::error::Error>> {
        let executable_directory = tempfile::tempdir()?;
        let settings_file = settings_file_path(executable_directory.path());
        std::fs::create_dir(&settings_file)?;

        let initialized = initialize(executable_directory.path());

        assert_eq!(initialized.search_directory, executable_directory.path());
        assert!(initialized.settings.remember_folder());
        assert!(
            initialized
                .warnings
                .iter()
                .any(|warning| warning.contains("session-only"))
        );
        Ok(())
    }
}
