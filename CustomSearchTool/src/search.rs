//! Parallel directory indexing and in-memory filename/path matching.

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PROGRESS_INTERVAL: usize = 1_000;
const ERROR_SAMPLE_LIMIT: usize = 3;
const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "wav", "flac", "m4a", "m4b", "m4r", "aac", "ogg", "opus", "wma", "aif", "aiff", "alac",
    "ape", "mid", "midi", "mka", "wv", "dsf", "dff", "caf", "au", "mp2", "amr",
];
const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "m4v", "webm", "wmv", "mpg", "mpeg", "mpeg4", "mts", "m2ts", "ts",
    "vob", "flv", "f4v", "ogv", "3gp", "divx", "rmvb", "asf", "mxf",
];

/// Broad file category used by the optional media filters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileKind {
    /// A recognized audio filename.
    Audio,
    /// A recognized video filename.
    Video,
    /// Any filename without a recognized media extension.
    Other,
}

impl FileKind {
    /// Classifies a filename using a case-insensitive extension check.
    #[must_use]
    pub fn from_filename(filename: &str) -> Self {
        let Some((_, extension)) = filename.rsplit_once('.') else {
            return Self::Other;
        };
        if AUDIO_EXTENSIONS
            .iter()
            .any(|candidate| extension.eq_ignore_ascii_case(candidate))
        {
            Self::Audio
        } else if VIDEO_EXTENSIONS
            .iter()
            .any(|candidate| extension.eq_ignore_ascii_case(candidate))
        {
            Self::Video
        } else {
            Self::Other
        }
    }

    /// Short uppercase tag displayed in the file list and inspector.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Audio => "AUD",
            Self::Video => "VID",
            Self::Other => "FILE",
        }
    }

    /// Human-readable category label for the inspector panel.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Audio => "Audio",
            Self::Video => "Video",
            Self::Other => "File",
        }
    }
}

/// Optional audio and video filters applied to an in-memory index.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MediaFilter {
    /// Whether recognized audio files should be included.
    pub audio: bool,
    /// Whether recognized video files should be included.
    pub video: bool,
}

impl MediaFilter {
    /// Creates a filter from the two independent UI toggles.
    #[must_use]
    pub const fn new(audio: bool, video: bool) -> Self {
        Self { audio, video }
    }

    /// Returns whether a file of `kind` passes the active media filter.
    #[must_use]
    pub const fn allows(self, kind: FileKind) -> bool {
        matches!(
            (self.audio, self.video, kind),
            (false, false, _)
                | (true, false, FileKind::Audio)
                | (false, true, FileKind::Video)
                | (true, true, FileKind::Audio | FileKind::Video)
        )
    }
}

/// Controls whether search tokens match filenames only or full relative folder paths.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SearchScope {
    /// Match tokens against filenames only.
    #[default]
    FilenameOnly,
    /// Match tokens against both the filename and its parent folder path.
    FilenameAndPath,
}

/// Normalizes text for accent-insensitive, case-insensitive substring matching.
#[must_use]
pub fn normalize(text: &str) -> String {
    deunicode::deunicode(text).to_lowercase()
}

/// Splits a query into normalized whitespace-separated tokens.
#[must_use]
pub fn normalize_tokens(query: &str) -> Vec<String> {
    normalize(query)
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Finds merged byte ranges in `display_name` that match any of `normalized_tokens`
/// under accent-insensitive, case-insensitive normalization.
#[must_use]
pub fn highlight_ranges(display_name: &str, normalized_tokens: &[String]) -> Vec<Range<usize>> {
    if display_name.is_empty() || normalized_tokens.is_empty() {
        return Vec::new();
    }

    let mut normalized = String::with_capacity(display_name.len());
    let mut byte_to_orig: Vec<Range<usize>> = Vec::with_capacity(display_name.len());

    for (start, ch) in display_name.char_indices() {
        let end = start + ch.len_utf8();
        let mapped = deunicode::deunicode_char(ch)
            .map(str::to_lowercase)
            .unwrap_or_else(|| ch.to_lowercase().to_string());
        for _ in 0..mapped.len() {
            byte_to_orig.push(start..end);
        }
        normalized.push_str(&mapped);
    }

    if normalized.is_empty() {
        return Vec::new();
    }

    let mut ranges: Vec<Range<usize>> = Vec::new();
    for token in normalized_tokens {
        if token.is_empty() {
            continue;
        }
        let mut search_from = 0;
        while let Some(offset) = normalized[search_from..].find(token.as_str()) {
            let match_start = search_from + offset;
            let match_end = match_start + token.len();
            if let (Some(first), Some(last)) = (
                byte_to_orig.get(match_start),
                byte_to_orig.get(match_end - 1),
            ) {
                ranges.push(first.start..last.end);
            }
            search_from = match_end;
        }
    }

    if ranges.is_empty() {
        return ranges;
    }

    ranges.sort_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(previous) = merged.last_mut()
            && range.start <= previous.end
        {
            previous.end = previous.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}

/// Files with the same case-insensitive filename, grouped by their locations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundFile {
    name: String,
    normalized_name: String,
    sort_key: String,
    kind: FileKind,
    paths: Vec<PathBuf>,
    parent_ids: Vec<usize>,
}

impl FoundFile {
    /// Returns the display filename retained from the first matching location.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns every indexed location containing this filename.
    #[must_use]
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// Returns the filename's media classification.
    #[must_use]
    pub fn kind(&self) -> FileKind {
        self.kind
    }

    fn matches_filename(&self, tokens: &[String]) -> bool {
        tokens
            .iter()
            .all(|token| self.normalized_name.contains(token.as_str()))
    }

    fn matches_filename_or_path(&self, tokens: &[String], normalized_parents: &[String]) -> bool {
        if self.matches_filename(tokens) {
            return true;
        }
        self.parent_ids.iter().any(|&parent_id| {
            let parent = normalized_parents.get(parent_id).map_or("", String::as_str);
            tokens.iter().all(|token| {
                self.normalized_name.contains(token.as_str()) || parent.contains(token.as_str())
            })
        })
    }
}

/// On-demand filesystem details for a single indexed file location.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FileDetails {
    /// File size in bytes, if readable.
    pub size_bytes: Option<u64>,
    /// Last-modified date formatted as `YYYY-MM-DD`, if readable.
    pub modified_date: Option<String>,
}

/// Reads lightweight metadata for a file location on demand.
#[must_use]
pub fn inspect_file_details(path: &Path) -> FileDetails {
    let Ok(metadata) = fs::metadata(path) else {
        return FileDetails::default();
    };
    let size_bytes = Some(metadata.len());
    let modified_date = metadata.modified().ok().and_then(format_system_date);
    FileDetails {
        size_bytes,
        modified_date,
    }
}

/// Formats a byte count using concise binary units (`B`, `KB`, `MB`, `GB`).
#[must_use]
pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let value = bytes as f64;
    if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

fn format_system_date(time: SystemTime) -> Option<String> {
    let secs = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let days = (secs / 86_400) as i64;
    // Civil date from Unix epoch days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    Some(format!("{year:04}-{m:02}-{d:02}"))
}

/// Progress emitted while a directory index is being built.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IndexProgress {
    /// Number of files successfully indexed so far.
    pub files_scanned: usize,
    /// Number of filesystem entries skipped because traversal failed.
    pub skipped_entries: usize,
}

/// Summary of traversal problems that did not prevent the index from completing.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IndexWarnings {
    skipped_entries: usize,
    samples: Vec<String>,
}

impl IndexWarnings {
    /// Returns the number of entries skipped during traversal.
    #[must_use]
    pub fn skipped_entries(&self) -> usize {
        self.skipped_entries
    }

    /// Returns up to three representative traversal error messages.
    #[must_use]
    pub fn samples(&self) -> &[String] {
        &self.samples
    }
}

/// An immutable filename and parent-path index for one directory tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryIndex {
    root: PathBuf,
    groups: Vec<FoundFile>,
    normalized_parents: Vec<String>,
    files_scanned: usize,
    elapsed: Duration,
    warnings: IndexWarnings,
}

impl DirectoryIndex {
    /// Returns the directory from which this index was built.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns all grouped filenames in stable alphabetical order.
    #[must_use]
    pub fn groups(&self) -> &[FoundFile] {
        &self.groups
    }

    /// Returns the number of files indexed, before duplicate filenames were grouped.
    #[must_use]
    pub fn files_scanned(&self) -> usize {
        self.files_scanned
    }

    /// Returns how long building this index took.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }

    /// Returns non-fatal problems encountered while traversing the directory.
    #[must_use]
    pub fn warnings(&self) -> &IndexWarnings {
        &self.warnings
    }

    /// Returns indices of groups matching `term`, `filter`, and `scope`.
    ///
    /// An empty query returns every group permitted by `filter`.
    #[must_use]
    pub fn matching_group_indices(
        &self,
        term: &str,
        filter: MediaFilter,
        scope: SearchScope,
    ) -> Vec<usize> {
        let tokens = normalize_tokens(term);

        self.groups
            .iter()
            .enumerate()
            .filter_map(|(index, group)| {
                if !filter.allows(group.kind) {
                    return None;
                }
                if tokens.is_empty() {
                    return Some(index);
                }
                let matched = match scope {
                    SearchScope::FilenameOnly => group.matches_filename(&tokens),
                    SearchScope::FilenameAndPath => {
                        group.matches_filename_or_path(&tokens, &self.normalized_parents)
                    }
                };
                matched.then_some(index)
            })
            .collect()
    }
}

/// Result of an index build that can be cooperatively cancelled.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IndexBuildOutcome {
    /// Indexing completed normally.
    Complete(DirectoryIndex),
    /// The cancellation flag was observed before indexing completed.
    Cancelled,
}

/// Fatal error encountered before a directory index could be built.
#[derive(Debug)]
pub enum IndexBuildError {
    /// Filesystem metadata for the requested path could not be read.
    Metadata {
        /// Path that could not be inspected.
        path: PathBuf,
        /// Underlying filesystem error.
        source: std::io::Error,
    },
    /// The supplied path exists but is not a directory.
    NotDirectory(PathBuf),
}

impl fmt::Display for IndexBuildError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Metadata { path, source } => {
                write!(formatter, "Could not inspect {}: {source}", path.display())
            }
            Self::NotDirectory(path) => {
                write!(
                    formatter,
                    "Search location is not a directory: {}",
                    path.display()
                )
            }
        }
    }
}

impl Error for IndexBuildError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Metadata { source, .. } => Some(source),
            Self::NotDirectory(_) => None,
        }
    }
}

/// Builds a reusable filename and parent-path index in parallel without following
/// symlinks or junctions.
///
/// Checks `cancelled` during traversal. Non-fatal traversal errors are recorded
/// in the completed index rather than silently discarded.
pub fn build_directory_index<F>(
    root: &Path,
    cancelled: &AtomicBool,
    on_progress: F,
) -> Result<IndexBuildOutcome, IndexBuildError>
where
    F: FnMut(IndexProgress) + Send,
{
    let started = Instant::now();
    let metadata = fs::metadata(root).map_err(|source| IndexBuildError::Metadata {
        path: root.to_path_buf(),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(IndexBuildError::NotDirectory(root.to_path_buf()));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Ok(IndexBuildOutcome::Cancelled);
    }

    let thread_count =
        std::thread::available_parallelism().map_or(4, |count| count.get().clamp(2, 8));
    build_directory_index_parallel(root, cancelled, started, thread_count, Some(on_progress))
}

fn build_directory_index_parallel<F>(
    root: &Path,
    cancelled: &AtomicBool,
    started: Instant,
    thread_count: usize,
    mut on_progress: Option<F>,
) -> Result<IndexBuildOutcome, IndexBuildError>
where
    F: FnMut(IndexProgress) + Send,
{
    struct BatchFlusher<'a> {
        entries: Vec<(String, PathBuf)>,
        target: &'a Mutex<Vec<Vec<(String, PathBuf)>>>,
    }

    impl Drop for BatchFlusher<'_> {
        fn drop(&mut self) {
            if !self.entries.is_empty()
                && let Ok(mut batches) = self.target.lock()
            {
                batches.push(std::mem::take(&mut self.entries));
            }
        }
    }

    let walker = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .follow_links(false)
        .threads(thread_count)
        .build_parallel();

    let files_scanned = AtomicUsize::new(0);
    let skipped_entries = AtomicUsize::new(0);
    let collected_batches: Mutex<Vec<Vec<(String, PathBuf)>>> = Mutex::new(Vec::new());
    let warning_samples: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let progress_callback: Mutex<&mut Option<F>> = Mutex::new(&mut on_progress);

    walker.run(|| {
        let mut flusher = BatchFlusher {
            entries: Vec::with_capacity(256),
            target: &collected_batches,
        };
        let files_scanned = &files_scanned;
        let skipped_entries = &skipped_entries;
        let warning_samples = &warning_samples;
        let progress_callback = &progress_callback;

        Box::new(move |entry_result| {
            if cancelled.load(Ordering::Relaxed) {
                return ignore::WalkState::Quit;
            }

            let entry = match entry_result {
                Ok(entry) => entry,
                Err(error) => {
                    skipped_entries.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut samples) = warning_samples.lock()
                        && samples.len() < ERROR_SAMPLE_LIMIT
                    {
                        samples.push(error.to_string());
                    }
                    return ignore::WalkState::Continue;
                }
            };

            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                return ignore::WalkState::Continue;
            }

            let count = files_scanned.fetch_add(1, Ordering::Relaxed) + 1;
            let display_name = entry.file_name().to_string_lossy().into_owned();
            flusher.entries.push((display_name, entry.into_path()));

            if count.is_multiple_of(PROGRESS_INTERVAL)
                && let Ok(mut guard) = progress_callback.try_lock()
                && let Some(callback) = guard.as_mut()
            {
                callback(IndexProgress {
                    files_scanned: count,
                    skipped_entries: skipped_entries.load(Ordering::Relaxed),
                });
            }

            ignore::WalkState::Continue
        })
    });

    if cancelled.load(Ordering::Relaxed) {
        return Ok(IndexBuildOutcome::Cancelled);
    }

    let batches = collected_batches
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let total_files = files_scanned.load(Ordering::Relaxed);
    let total_skipped = skipped_entries.load(Ordering::Relaxed);
    let samples = warning_samples
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let mut groups = Vec::<FoundFile>::with_capacity(total_files);
    let mut group_by_name = HashMap::<String, usize>::with_capacity(total_files);
    let mut parent_id_by_path = HashMap::<PathBuf, usize>::new();
    let mut normalized_parents = Vec::<String>::new();

    for batch in batches {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(IndexBuildOutcome::Cancelled);
        }
        for (display_name, path) in batch {
            let parent_id =
                intern_parent(root, &path, &mut parent_id_by_path, &mut normalized_parents);
            let duplicate_key = display_name.to_lowercase();

            if let Some(&group_index) = group_by_name.get(&duplicate_key) {
                groups[group_index].paths.push(path);
                if !groups[group_index].parent_ids.contains(&parent_id) {
                    groups[group_index].parent_ids.push(parent_id);
                }
            } else {
                let group_index = groups.len();
                group_by_name.insert(duplicate_key.clone(), group_index);
                groups.push(FoundFile {
                    normalized_name: normalize(&display_name),
                    sort_key: duplicate_key,
                    kind: FileKind::from_filename(&display_name),
                    name: display_name,
                    paths: vec![path],
                    parent_ids: vec![parent_id],
                });
            }
        }
    }

    groups.sort_by(|left, right| left.sort_key.cmp(&right.sort_key));
    for group in &mut groups {
        group.paths.sort();
    }

    let final_progress = IndexProgress {
        files_scanned: total_files,
        skipped_entries: total_skipped,
    };
    if let Ok(mut guard) = progress_callback.lock()
        && let Some(callback) = guard.as_mut()
    {
        callback(final_progress);
    }

    Ok(IndexBuildOutcome::Complete(DirectoryIndex {
        root: root.to_path_buf(),
        groups,
        normalized_parents,
        files_scanned: total_files,
        elapsed: started.elapsed(),
        warnings: IndexWarnings {
            skipped_entries: total_skipped,
            samples,
        },
    }))
}

fn intern_parent(
    root: &Path,
    file_path: &Path,
    parent_id_by_path: &mut HashMap<PathBuf, usize>,
    normalized_parents: &mut Vec<String>,
) -> usize {
    let parent = file_path.parent().unwrap_or(root);
    if let Some(&id) = parent_id_by_path.get(parent) {
        return id;
    }
    let id = normalized_parents.len();
    let relative = parent.strip_prefix(root).unwrap_or(parent);
    normalized_parents.push(normalize(&relative.to_string_lossy()));
    parent_id_by_path.insert(parent.to_path_buf(), id);
    id
}

#[cfg(test)]
mod tests {
    use super::{
        FileKind, IndexBuildOutcome, MediaFilter, SearchScope, build_directory_index,
        format_file_size, highlight_ranges, normalize, normalize_tokens,
    };
    use std::error::Error;
    use std::fs;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn normalize_is_case_and_accent_insensitive() {
        assert_eq!(normalize("BeyoncÉ"), "beyonce");
    }

    #[test]
    fn index_groups_case_insensitive_names_and_supports_multi_word_queries()
    -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        let first = temporary.path().join("first");
        let second = temporary.path().join("second");
        fs::create_dir_all(&first)?;
        fs::create_dir_all(&second)?;
        fs::write(first.join("Red Axes - Track.MP3"), [])?;
        fs::write(second.join("red axes - track.mp3"), [])?;
        fs::write(second.join("Café del Mar.flac"), [])?;

        let outcome = build_directory_index(temporary.path(), &AtomicBool::new(false), |_| {})?;
        let IndexBuildOutcome::Complete(index) = outcome else {
            return Err("index was unexpectedly cancelled".into());
        };

        assert_eq!(index.files_scanned(), 3);
        assert_eq!(index.groups().len(), 2);

        let multi_word = index.matching_group_indices(
            "red track",
            MediaFilter::default(),
            SearchScope::FilenameOnly,
        );
        assert_eq!(multi_word.len(), 1);
        assert_eq!(index.groups()[multi_word[0]].paths().len(), 2);

        let accent_matches = index.matching_group_indices(
            "cafe mar",
            MediaFilter::default(),
            SearchScope::FilenameOnly,
        );
        assert_eq!(accent_matches.len(), 1);
        assert_eq!(
            index.groups()[accent_matches[0]].name(),
            "Café del Mar.flac"
        );
        Ok(())
    }

    #[test]
    fn empty_query_returns_all_items_allowed_by_media_filter() -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        fs::write(temporary.path().join("a.mp3"), [])?;
        fs::write(temporary.path().join("b.mkv"), [])?;
        fs::write(temporary.path().join("c.txt"), [])?;

        let outcome = build_directory_index(temporary.path(), &AtomicBool::new(false), |_| {})?;
        let IndexBuildOutcome::Complete(index) = outcome else {
            return Err("index was unexpectedly cancelled".into());
        };

        assert_eq!(
            index
                .matching_group_indices("", MediaFilter::default(), SearchScope::FilenameOnly)
                .len(),
            3
        );
        assert_eq!(
            index
                .matching_group_indices(
                    "",
                    MediaFilter::new(true, false),
                    SearchScope::FilenameOnly
                )
                .len(),
            1
        );
        Ok(())
    }

    #[test]
    fn folder_path_scope_matches_artist_and_album_directories() -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        let album = temporary.path().join("Daft Punk").join("Discovery");
        fs::create_dir_all(&album)?;
        fs::write(album.join("01 - One More Time.flac"), [])?;

        let outcome = build_directory_index(temporary.path(), &AtomicBool::new(false), |_| {})?;
        let IndexBuildOutcome::Complete(index) = outcome else {
            return Err("index was unexpectedly cancelled".into());
        };

        assert!(
            index
                .matching_group_indices(
                    "daft time",
                    MediaFilter::default(),
                    SearchScope::FilenameOnly,
                )
                .is_empty()
        );
        assert_eq!(
            index
                .matching_group_indices(
                    "daft time",
                    MediaFilter::default(),
                    SearchScope::FilenameAndPath,
                )
                .len(),
            1
        );
        Ok(())
    }

    #[test]
    fn highlight_ranges_maps_accents_and_multiple_tokens() {
        let name = "Café del Mar - BeyoncÉ.flac";
        let tokens = normalize_tokens("cafe beyonce");
        let ranges = highlight_ranges(name, &tokens);

        let highlighted: Vec<&str> = ranges.into_iter().map(|r| &name[r]).collect();
        assert_eq!(highlighted, vec!["Café", "BeyoncÉ"]);
    }

    #[test]
    fn index_honors_preexisting_cancellation() -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        let cancelled = AtomicBool::new(true);
        let outcome = build_directory_index(temporary.path(), &cancelled, |_| {})?;
        assert_eq!(outcome, IndexBuildOutcome::Cancelled);
        Ok(())
    }

    #[test]
    fn file_kind_recognizes_media_extensions_case_insensitively() {
        assert_eq!(FileKind::from_filename("Track.MP3"), FileKind::Audio);
        assert_eq!(FileKind::from_filename("concert.FlAc"), FileKind::Audio);
        assert_eq!(FileKind::from_filename("master.DSF"), FileKind::Audio);
        assert_eq!(FileKind::from_filename("Movie.MkV"), FileKind::Video);
        assert_eq!(FileKind::from_filename("episode.M2TS"), FileKind::Video);
        assert_eq!(FileKind::from_filename("cover.jpg"), FileKind::Other);
        assert_eq!(FileKind::from_filename("README"), FileKind::Other);
    }

    #[test]
    fn media_filter_supports_all_four_toggle_combinations() -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        fs::write(temporary.path().join("sample-song.mp3"), [])?;
        fs::write(temporary.path().join("sample-movie.mkv"), [])?;
        fs::write(temporary.path().join("sample-notes.txt"), [])?;
        let outcome = build_directory_index(temporary.path(), &AtomicBool::new(false), |_| {})?;
        let IndexBuildOutcome::Complete(index) = outcome else {
            return Err("index was unexpectedly cancelled".into());
        };

        assert_eq!(
            index
                .matching_group_indices("sample", MediaFilter::default(), SearchScope::FilenameOnly)
                .len(),
            3
        );
        assert_eq!(
            index
                .matching_group_indices(
                    "sample",
                    MediaFilter::new(true, false),
                    SearchScope::FilenameOnly,
                )
                .len(),
            1
        );
        assert_eq!(
            index
                .matching_group_indices(
                    "sample",
                    MediaFilter::new(false, true),
                    SearchScope::FilenameOnly,
                )
                .len(),
            1
        );
        assert_eq!(
            index
                .matching_group_indices(
                    "sample",
                    MediaFilter::new(true, true),
                    SearchScope::FilenameOnly,
                )
                .len(),
            2
        );
        Ok(())
    }

    #[test]
    fn file_size_formatting_covers_bytes_to_gigabytes() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(4096), "4 KB");
        assert_eq!(format_file_size(15_728_640), "15.0 MB");
        assert_eq!(format_file_size(2_684_354_560), "2.50 GB");
    }
}
