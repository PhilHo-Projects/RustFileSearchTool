#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui;
use log::info;
use rfd::FileDialog;
use std::path::{Path, PathBuf};

/// Normalizes text for fuzzy matching: lowercase + remove accents
pub fn normalize(text: &str) -> String {
    deunicode::deunicode(text).to_lowercase()
}

fn main() -> eframe::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    info!("🚀 Search Tool Starting (Consolidated & Instant-Select)...");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Custom File Search Tool",
        options,
        Box::new(|cc| {
            // Setup beautiful premium dark theme styling
            let mut visuals = egui::Visuals::dark();
            visuals.window_fill = egui::Color32::from_rgb(18, 18, 22);
            visuals.panel_fill = egui::Color32::from_rgb(18, 18, 22);
            visuals.extreme_bg_color = egui::Color32::from_rgb(12, 12, 14);
            visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(26, 26, 32);
            visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(32, 32, 40);
            visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(44, 44, 54);
            visuals.widgets.active.bg_fill = egui::Color32::from_rgb(52, 52, 64);
            
            // Neon teal accent colors
            visuals.selection.bg_fill = egui::Color32::from_rgb(0, 191, 165);
            visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(224, 242, 241));
            visuals.hyperlink_color = egui::Color32::from_rgb(0, 229, 255);
            
            visuals.window_rounding = 12.0.into();
            visuals.widgets.noninteractive.rounding = 8.0.into();
            visuals.widgets.inactive.rounding = 8.0.into();
            visuals.widgets.hovered.rounding = 8.0.into();
            visuals.widgets.active.rounding = 8.0.into();

            let mut style = (*cc.egui_ctx.style()).clone();
            style.visuals = visuals;
            style.spacing.item_spacing = egui::vec2(12.0, 10.0);
            style.spacing.button_padding = egui::vec2(12.0, 7.0);
            cc.egui_ctx.set_style(style);

            Ok(Box::new(SearchApp::default()))
        }),
    )
}

/// Represents a file found during the search, containing its name and all full paths where it resides.
#[derive(Clone, Debug)]
pub struct FoundFile {
    pub name: String,
    pub paths: Vec<PathBuf>,
}

enum SearchResult {
    Progress { scanned: usize },
    Success {
        results: Vec<FoundFile>,
        scanned: usize,
    },
    Error(String),
}

struct SearchApp {
    search_directory: String,
    #[allow(dead_code)]
    target_directory: String,
    search_term: String,
    
    // Results
    matching_files: Vec<FoundFile>,
    selected_file: Option<FoundFile>,
    search_performed: bool,
    status_message: String,
    operation_result: Option<(String, egui::Color32)>,
    
    // Stats
    files_scanned: usize,

    // Threading status
    search_rx: Option<std::sync::mpsc::Receiver<SearchResult>>,
    is_searching: bool,
}

impl Default for SearchApp {
    fn default() -> Self {
        Self {
            search_directory: r"E:\ELECTRONIC MUSIC FOLDER".to_string(),
            target_directory: r"E:\ELECTRONIC MUSIC FOLDER".to_string(),
            search_term: String::new(),
            matching_files: Vec::new(),
            selected_file: None,
            search_performed: false,
            status_message: String::new(),
            operation_result: None,
            files_scanned: 0,
            search_rx: None,
            is_searching: false,
        }
    }
}

impl SearchApp {
    fn find_matching_files(&mut self, ctx: egui::Context) {
        self.matching_files.clear();
        self.selected_file = None;
        self.search_performed = true;
        self.operation_result = None;
        self.is_searching = true;
        self.files_scanned = 0;
        self.status_message = "🔍 Starting scan...".to_string();

        let (tx, rx) = std::sync::mpsc::channel();
        self.search_rx = Some(rx);

        let search_dir = self.search_directory.clone();
        let term = self.search_term.clone();

        std::thread::spawn(move || {
            let path = Path::new(&search_dir);
            if !path.exists() {
                let _ = tx.send(SearchResult::Error(format!("❌ Search folder does not exist: {}", search_dir)));
                ctx.request_repaint();
                return;
            }

            let target_norm = normalize(&term);
            let mut matches_map: std::collections::HashMap<String, Vec<PathBuf>> = std::collections::HashMap::new();
            let mut scanned = 0;

            for entry in walkdir::WalkDir::new(path)
                .follow_links(true)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                scanned += 1;
                if scanned % 1000 == 0 {
                    let _ = tx.send(SearchResult::Progress { scanned });
                    ctx.request_repaint();
                }

                if entry.file_type().is_file() {
                    if let Some(name) = entry.file_name().to_str() {
                        let name_norm = normalize(name);
                        if name_norm.contains(&target_norm) {
                            matches_map.entry(name.to_string())
                                .or_default()
                                .push(entry.path().to_path_buf());
                        }
                    }
                }
            }

            // Convert to a sorted vector of FoundFile
            let mut results: Vec<FoundFile> = matches_map.into_iter()
                .map(|(name, paths)| FoundFile { name, paths })
                .collect();
            
            // Sort results alphabetically by filename
            results.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

            let _ = tx.send(SearchResult::Success { results, scanned });
            ctx.request_repaint();
        });
    }

    fn highlight_in_explorer(&self, full_path: &Path) {
        let path_str = full_path.to_string_lossy();
        let _ = std::process::Command::new("explorer")
            .arg("/select,")
            .arg(path_str.as_ref())
            .spawn();
    }

    fn play_file(&self, full_path: &Path) {
        let path_str = full_path.to_string_lossy();
        let _ = std::process::Command::new("cmd")
            .args(["/c", "start", "", &path_str])
            .spawn();
    }

    #[allow(dead_code)]
    fn handle_copy(&mut self, source: &Path) {
        let file_name = match source.file_name() {
            Some(name) => name,
            None => {
                self.operation_result = Some((
                    "❌ Could not determine filename".to_string(),
                    egui::Color32::from_rgb(239, 83, 80),
                ));
                return;
            }
        };
        let dest_dir = Path::new(&self.target_directory);
        if !dest_dir.exists() {
            self.operation_result = Some((
                format!("❌ Target directory not found: {}", self.target_directory),
                egui::Color32::from_rgb(239, 83, 80),
            ));
            return;
        }
        if let Some(parent) = source.parent() {
            if let (Ok(p1), Ok(p2)) = (parent.canonicalize(), dest_dir.canonicalize()) {
                if p1 == p2 {
                    self.operation_result = Some((
                        "⚠️ File is already in the target directory!".to_string(),
                        egui::Color32::from_rgb(255, 179, 0),
                    ));
                    return;
                }
            }
        }
        let dest_path = dest_dir.join(file_name);
        match std::fs::copy(source, &dest_path) {
            Ok(_) => {
                self.operation_result = Some((
                    format!("✅ Copied to {}", self.target_directory),
                    egui::Color32::from_rgb(76, 175, 80),
                ));
                // Update in-memory paths immediately
                if let Some(ref mut selected) = self.selected_file {
                    if !selected.paths.contains(&dest_path) {
                        selected.paths.push(dest_path.clone());
                    }
                    if let Some(file_in_list) = self.matching_files.iter_mut().find(|f| f.name == selected.name) {
                        if !file_in_list.paths.contains(&dest_path) {
                            file_in_list.paths.push(dest_path);
                        }
                    }
                }
            }
            Err(e) => {
                self.operation_result = Some((
                    format!("❌ Copy error: {}", e),
                    egui::Color32::from_rgb(239, 83, 80),
                ));
            }
        }
    }

    #[allow(dead_code)]
    fn handle_move(&mut self, source: &Path) {
        let file_name = match source.file_name() {
            Some(name) => name,
            None => {
                self.operation_result = Some((
                    "❌ Could not determine filename".to_string(),
                    egui::Color32::from_rgb(239, 83, 80),
                ));
                return;
            }
        };
        let dest_dir = Path::new(&self.target_directory);
        if !dest_dir.exists() {
            self.operation_result = Some((
                format!("❌ Target directory not found: {}", self.target_directory),
                egui::Color32::from_rgb(239, 83, 80),
            ));
            return;
        }
        if let Some(parent) = source.parent() {
            if let (Ok(p1), Ok(p2)) = (parent.canonicalize(), dest_dir.canonicalize()) {
                if p1 == p2 {
                    self.operation_result = Some((
                        "⚠️ File is already in the target directory!".to_string(),
                        egui::Color32::from_rgb(255, 179, 0),
                    ));
                    return;
                }
            }
        }
        let dest_path = dest_dir.join(file_name);
        match std::fs::copy(source, &dest_path) {
            Ok(_) => match std::fs::remove_file(source) {
                Ok(_) => {
                    self.operation_result = Some((
                        format!("✅ Moved to {}", self.target_directory),
                        egui::Color32::from_rgb(76, 175, 80),
                    ));
                    // Update in-memory paths immediately: remove old, add new
                    if let Some(ref mut selected) = self.selected_file {
                        selected.paths.retain(|p| p != source);
                        if !selected.paths.contains(&dest_path) {
                            selected.paths.push(dest_path.clone());
                        }
                        if let Some(file_in_list) = self.matching_files.iter_mut().find(|f| f.name == selected.name) {
                            file_in_list.paths.retain(|p| p != source);
                            if !file_in_list.paths.contains(&dest_path) {
                                file_in_list.paths.push(dest_path);
                            }
                        }
                    }
                }
                Err(e) => {
                    self.operation_result = Some((
                        format!("⚠️ Copied, but failed to delete original: {}", e),
                        egui::Color32::from_rgb(255, 179, 0),
                    ));
                }
            },
            Err(e) => {
                self.operation_result = Some((
                    format!("❌ Move error: {}", e),
                    egui::Color32::from_rgb(239, 83, 80),
                ));
            }
        }
    }
}

impl eframe::App for SearchApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Poll search channel
        if let Some(rx) = self.search_rx.take() {
            let mut keep_rx = true;
            while let Ok(res) = rx.try_recv() {
                match res {
                    SearchResult::Progress { scanned } => {
                        self.files_scanned = scanned;
                        self.status_message = format!("🔍 Scanning ({} files checked)...", scanned);
                    }
                    SearchResult::Success { results, scanned } => {
                        self.matching_files = results;
                        self.files_scanned = scanned;
                        self.status_message = format!("✅ Scan complete: {} files checked", scanned);
                        self.is_searching = false;
                        keep_rx = false;
                    }
                    SearchResult::Error(err) => {
                        self.operation_result = Some((err, egui::Color32::from_rgb(239, 83, 80)));
                        self.status_message.clear();
                        self.is_searching = false;
                        keep_rx = false;
                    }
                }
            }
            if keep_rx {
                self.search_rx = Some(rx);
            }
        }

        // Topbar header
        egui::TopBottomPanel::top("top_panel")
            .frame(egui::Frame::none()
                .fill(egui::Color32::from_rgb(14, 14, 17))
                .inner_margin(egui::Margin::symmetric(20.0, 14.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("🔍 Custom File Search Tool")
                            .size(22.0)
                            .strong()
                            .color(egui::Color32::WHITE),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.is_searching {
                            ui.add(egui::Spinner::new().size(18.0));
                        }
                    });
                });
            });

        // Main workspace
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(4.0);

            // Group input controls inside a premium card
            egui::Frame::none()
                .fill(egui::Color32::from_rgb(26, 26, 32))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(44, 44, 54)))
                .rounding(10.0)
                .inner_margin(16.0)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        // Row 1: Search In
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("📁 Search In:").strong().size(14.0));
                            ui.add_sized(
                                [ui.available_width() - 110.0, 24.0],
                                egui::TextEdit::singleline(&mut self.search_directory)
                                    .hint_text("Path to music library...")
                            );
                            if ui.button("Browse...").clicked() {
                                if let Some(path) = FileDialog::new()
                                    .set_directory(&self.search_directory)
                                    .pick_folder()
                                {
                                    self.search_directory = path.display().to_string();
                                }
                            }
                        });

                        ui.add_space(8.0);

                        // Row 2: Search Term
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("🔤 Search Term:").strong().size(14.0));
                            let text_edit_response = ui.add_sized(
                                [ui.available_width() - 110.0, 24.0],
                                egui::TextEdit::singleline(&mut self.search_term)
                                    .hint_text("Type song name, artist, folder, etc. (Double-click matches to instantly Play)"),
                            );
                            if text_edit_response.changed() || (text_edit_response.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter))) {
                                if self.search_term.trim().len() >= 2 {
                                    self.find_matching_files(ctx.clone());
                                }
                            }
                            if ui.button("Clear").clicked() {
                                self.search_term.clear();
                                self.matching_files.clear();
                                self.selected_file = None;
                                self.search_performed = false;
                                self.status_message.clear();
                            }
                        });
                    });
                });

            // Display Operation Banner
            let mut close_clicked = false;
            if let Some((msg, color)) = &self.operation_result {
                let msg_cloned = msg.clone();
                let color_copied = *color;
                ui.add_space(8.0);
                let fill_color = if color_copied == egui::Color32::from_rgb(239, 83, 80) {
                    egui::Color32::from_rgb(38, 24, 26) // Deep Dark Red
                } else if color_copied == egui::Color32::from_rgb(76, 175, 80) {
                    egui::Color32::from_rgb(20, 34, 22) // Deep Dark Green
                } else {
                    egui::Color32::from_rgb(34, 30, 20) // Deep Dark Yellow
                };

                egui::Frame::none()
                    .fill(fill_color)
                    .stroke(egui::Stroke::new(1.0, color_copied))
                    .rounding(8.0)
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&msg_cloned).strong().color(color_copied).size(14.0));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("✕").clicked() {
                                    close_clicked = true;
                                }
                            });
                        });
                    });
            }
            if close_clicked {
                self.operation_result = None;
            }

            // Display current status or scanning state
            if !self.status_message.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&self.status_message).color(egui::Color32::from_rgb(0, 229, 255)).size(13.0));
                });
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);

            // Welcome splash screen when no search has been performed
            if !self.search_performed {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("🎵 Fast Music Finder")
                            .size(32.0)
                            .strong()
                            .color(egui::Color32::from_rgb(0, 245, 212)),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Type an artist, song name, or genre above to scan instantly.")
                            .size(16.0)
                            .color(egui::Color32::from_rgb(160, 170, 190)),
                    );
                    ui.add_space(24.0);
                    
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgb(26, 26, 32))
                        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(44, 44, 54)))
                        .rounding(12.0)
                        .inner_margin(20.0)
                        .show(ui, |ui| {
                            ui.set_max_width(500.0);
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("💡 Quick Tips:").strong().size(15.0).color(egui::Color32::WHITE));
                                ui.add_space(8.0);
                                ui.label(egui::RichText::new("• Double-click any song in the results to instantly play/open it.").size(13.0).color(egui::Color32::from_rgb(180, 180, 200)));
                                ui.add_space(6.0);
                                ui.label(egui::RichText::new("• Select a song to view every folder it resides in across your library.").size(13.0).color(egui::Color32::from_rgb(180, 180, 200)));
                                ui.add_space(6.0);
                                ui.label(egui::RichText::new("• Open the containing folder in Explorer to manage or organize files.").size(13.0).color(egui::Color32::from_rgb(180, 180, 200)));
                            });
                        });
                });
            } else {
                ui.columns(2, |columns| {
                    // Left Column (File list)
                    columns[0].vertical(|ui| {
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgb(26, 26, 32))
                            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(44, 44, 54)))
                            .rounding(10.0)
                            .inner_margin(12.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("🎵 Matching File Names")
                                            .strong()
                                            .size(16.0)
                                            .color(egui::Color32::WHITE),
                                    );
                                    if self.is_searching {
                                        ui.add(egui::Spinner::new().size(14.0));
                                    }
                                });
                                ui.separator();
                                ui.add_space(4.0);
                                
                                egui::ScrollArea::vertical()
                                    .id_salt("files_area")
                                    .auto_shrink([false; 2])
                                    .show(ui, |ui| {
                                        if self.matching_files.is_empty() {
                                            if self.is_searching {
                                                ui.colored_label(egui::Color32::GRAY, "Scanning directory...");
                                            } else {
                                                ui.colored_label(egui::Color32::GRAY, "No matches found.");
                                            }
                                        } else {
                                            for found_file in self.matching_files.clone() {
                                                let is_selected = self.selected_file.as_ref().map(|f| &f.name) == Some(&found_file.name);
                                                
                                                let bg_color = if is_selected {
                                                    egui::Color32::from_rgb(32, 40, 60)
                                                } else {
                                                    egui::Color32::from_rgb(22, 24, 32)
                                                };
                                                
                                                let border_color = if is_selected {
                                                    egui::Color32::from_rgb(0, 245, 212)
                                                } else {
                                                    egui::Color32::from_rgb(44, 48, 64)
                                                };

                                                let text_color = if is_selected {
                                                    egui::Color32::from_rgb(0, 245, 212)
                                                } else {
                                                    egui::Color32::from_rgb(220, 220, 235)
                                                };

                                                let count = found_file.paths.len();
                                                let loc_text = if count == 1 { "1 location".to_string() } else { format!("{} locations", count) };
                                                let icon = if found_file.name.ends_with(".mp3") || found_file.name.ends_with(".wav") || found_file.name.ends_with(".flac") {
                                                    "🎵"
                                                } else {
                                                    "📄"
                                                };
                                                
                                                let button_content = egui::RichText::new(format!("{}  {}\n   📍 {}", icon, found_file.name, loc_text))
                                                    .color(text_color)
                                                    .size(13.0);

                                                let button = egui::Button::new(button_content)
                                                    .fill(bg_color)
                                                    .stroke(egui::Stroke::new(1.0, border_color))
                                                    .rounding(8.0);

                                                let resp = ui.add_sized([ui.available_width(), 46.0], button);
                                                
                                                if resp.clicked() {
                                                    self.selected_file = Some(found_file.clone());
                                                }
                                                if resp.double_clicked() {
                                                    if let Some(first_path) = found_file.paths.first() {
                                                        self.play_file(first_path);
                                                    }
                                                }
                                                
                                                ui.add_space(4.0);
                                            }
                                        }
                                    });
                            });
                    });

                    // Right Column (File actions)
                    columns[1].vertical(|ui| {
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgb(26, 26, 32))
                            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(44, 44, 54)))
                            .rounding(10.0)
                            .inner_margin(12.0)
                            .show(ui, |ui| {
                                if let Some(selected) = &self.selected_file {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("📍 Locations & Actions")
                                                .strong()
                                                .size(16.0)
                                                .color(egui::Color32::WHITE),
                                        );
                                    });
                                    ui.label(
                                        egui::RichText::new(&selected.name)
                                            .italics()
                                            .color(egui::Color32::from_rgb(0, 245, 212))
                                            .strong()
                                            .size(14.0),
                                    );
                                    ui.separator();
                                    
                                    egui::ScrollArea::vertical()
                                        .id_salt("locations_area")
                                        .auto_shrink([false; 2])
                                        .show(ui, |ui| {
                                            if selected.paths.is_empty() {
                                                ui.colored_label(egui::Color32::GRAY, "No instances found.");
                                            } else {
                                                for path in selected.paths.clone() {
                                                    egui::Frame::none()
                                                        .fill(egui::Color32::from_rgb(32, 32, 40))
                                                        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(52, 52, 64)))
                                                        .rounding(6.0)
                                                        .inner_margin(10.0)
                                                        .show(ui, |ui| {
                                                            ui.vertical(|ui| {
                                                                if let Some(parent) = path.parent() {
                                                                    ui.label(
                                                                        egui::RichText::new(format!("📂 {}", parent.display()))
                                                                            .size(13.0)
                                                                            .color(egui::Color32::from_rgb(180, 180, 200)),
                                                                    );
                                                                }
                                                                ui.add_space(8.0);
                                                                ui.horizontal(|ui| {
                                                                    let play_button = egui::Button::new(
                                                                        egui::RichText::new("▶ Play / Open")
                                                                            .color(egui::Color32::from_rgb(10, 11, 15))
                                                                            .strong()
                                                                    ).fill(egui::Color32::from_rgb(0, 245, 212)) // Glowing cyan fill
                                                                    .rounding(6.0);
                                                                    
                                                                    let folder_button = egui::Button::new(
                                                                        egui::RichText::new("📂 Open Folder")
                                                                            .color(egui::Color32::WHITE)
                                                                    ).fill(egui::Color32::from_rgb(44, 48, 64))
                                                                    .rounding(6.0);

                                                                    if ui.add(play_button).clicked() {
                                                                        self.play_file(&path);
                                                                    }
                                                                    ui.add_space(4.0);
                                                                    if ui.add(folder_button).clicked() {
                                                                        self.highlight_in_explorer(&path);
                                                                    }
                                                                });
                                                            });
                                                        });
                                                    ui.add_space(8.0);
                                                }
                                            }
                                        });
                                } else {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(100.0);
                                        ui.label(
                                            egui::RichText::new("Select a file from the list\nto view actions and paths.")
                                                .color(egui::Color32::GRAY)
                                                .size(14.0)
                                        );
                                    });
                                }
                            });
                    });
                });
            }
        });
    }
}
