#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::SystemTime;

// Po tylu dniach bez zmian projekt uznajemy za stary.
const OLD_DAYS: u64 = 60;

const BG: egui::Color32 = egui::Color32::from_gray(24);
const SURFACE: egui::Color32 = egui::Color32::from_gray(33);
const HOVER: egui::Color32 = egui::Color32::from_gray(31);
const SELECTED: egui::Color32 = egui::Color32::from_gray(40);
const LINE: egui::Color32 = egui::Color32::from_gray(52);
const TEXT: egui::Color32 = egui::Color32::from_gray(236);
const MUTED: egui::Color32 = egui::Color32::from_gray(166);
const WARN: egui::Color32 = egui::Color32::from_rgb(230, 170, 90);
// Kolory kafelków projektów.
const TILES: [egui::Color32; 6] = [
    egui::Color32::from_rgb(139, 92, 246),
    egui::Color32::from_rgb(219, 80, 160),
    egui::Color32::from_rgb(229, 83, 72),
    egui::Color32::from_rgb(59, 130, 246),
    egui::Color32::from_rgb(20, 160, 140),
    egui::Color32::from_rgb(202, 138, 4),
];
const ROW: f32 = 54.0;
const MAX_WIDTH: f32 = 1050.0;

struct Item {
    path: PathBuf,
    bytes: u64,
    // Ile dni temu ostatnio zmieniono kod projektu.
    days: u64,
    icon: Option<egui::ColorImage>,
    // Ikona wysłana do karty graficznej, tworzona przy pierwszym rysowaniu.
    texture: Option<egui::TextureHandle>,
}

// Wiadomości z wątku w tle. Zamknięcie kanału oznacza koniec skanowania.
enum Msg {
    // Który folder właśnie trafia do Kosza.
    Removing(String),
    // Błędy usuwania i liczba przeniesionych.
    Removed(Vec<String>, usize),
    Found(Item),
}

// Folder można odtworzyć tylko, gdy obok leży plik, z którego powstał.
fn is_junk(path: &Path) -> bool {
    let manifest = match path.file_name().and_then(|n| n.to_str()) {
        Some("node_modules") => "package.json",
        Some("target") => "Cargo.toml",
        _ => return false,
    };
    path.with_file_name(manifest).is_file()
}

// Podfoldery i pliki, bez skrótów (symlinków), żeby nie wyjść poza wybrany folder.
fn entries(dir: &Path) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink()))
}

// ponytail: pliki bez dostępu są pomijane, więc rozmiar może być zaniżony.
fn size(dir: &Path) -> u64 {
    entries(dir)
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

// Data najnowszego pliku w projekcie, bez folderów generowanych przez narzędzia.
fn newest(dir: &Path) -> SystemTime {
    entries(dir)
        .filter(|e| {
            let name = e.file_name();
            !["node_modules", "target", ".next", ".git"]
                .iter()
                .any(|skip| name == *skip)
        })
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if meta.is_dir() {
                Some(newest(&e.path()))
            } else {
                meta.modified().ok()
            }
        })
        .max()
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

// Tylko szuka folderów do usunięcia, bez liczenia, więc jest szybkie.
fn find(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in entries(dir) {
        // `file_type` przychodzi razem z listą plików; `path.is_dir()` pytałoby dysk drugi raz.
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        // W `.git` nie ma czego szukać. `.next` to wynik budowania Next.js,
        // jego node_modules nie odtworzy `npm install`.
        let name = entry.file_name();
        if name == ".git" || name == ".next" {
            continue;
        }
        let path = entry.path();
        if is_junk(&path) {
            found.push(path);
        } else {
            find(&path, found);
        }
    }
}

// Typowe miejsca na ikonę, od najlepszej jakości.
// ponytail: tylko PNG i ICO; SVG wymagałoby dodatkowej biblioteki.
const ICONS: [&str; 15] = [
    "build/icon.png",
    "build/icon.ico",
    "src-tauri/icons/128x128.png",
    "public/icon.png",
    "src/app/icon.png",
    "app/icon.png",
    "assets/icon.png",
    "icon.png",
    "public/logo.png",
    "logo.png",
    "public/favicon.png",
    "public/favicon.ico",
    "src/app/favicon.ico",
    "app/favicon.ico",
    "favicon.ico",
];

// Domyślna ikona create-next-app to nie ikona projektu.
// ponytail: poznajemy ją po rozmiarze pliku; przy fałszywych trafieniach porównać treść.
fn is_template_icon(file: &Path) -> bool {
    file.ends_with("favicon.ico")
        && fs::metadata(file).is_ok_and(|m| [15_086, 25_931].contains(&m.len()))
}

// Pierwsza ikona, którą da się odczytać, zmniejszona do rozmiaru kafelka.
fn project_icon(project: &Path) -> Option<egui::ColorImage> {
    let image = ICONS
        .iter()
        .map(|file| project.join(file))
        .filter(|file| !is_template_icon(file))
        .find_map(|file| image::open(file).ok())?
        .thumbnail(96, 96)
        .to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, &image))
}

fn measure(path: PathBuf) -> Item {
    let age = path
        .parent()
        .and_then(|project| newest(project).elapsed().ok())
        .unwrap_or_default();
    Item {
        bytes: size(&path),
        days: age.as_secs() / 86_400,
        icon: path.parent().and_then(project_icon),
        texture: None,
        path,
    }
}

// Wysyła każdy folder od razu, gdy go policzy.
fn scan(root: &Path, tx: &Sender<Msg>) {
    let mut paths = Vec::new();
    find(root, &mut paths);
    // Liczenie to głównie czekanie na dysk, więc foldery idą równolegle.
    // ponytail: wątek na folder; przy setkach folderów zrobić pulę wątków.
    thread::scope(|scope| {
        for path in paths {
            scope.spawn(move || {
                let _ = tx.send(Msg::Found(measure(path)));
            });
        }
    });
}

// Przenosi do Kosza. Sprawdza folder jeszcze raz, bo od skanu mógł się zmienić.
fn remove(path: &Path) -> Option<String> {
    if !is_junk(path) {
        return None;
    }
    trash::delete(path)
        .err()
        .map(|e| format!("{}: {e}", path.display()))
}

// Zapamiętany folder leży w pliku unbloat/folder.txt w katalogu APPDATA.
fn memory() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("unbloat/folder.txt"))
}

// Brak pamięci to drobiazg, więc błędy zapisu i odczytu pomijamy.
fn remember(folder: &Path) {
    if let (Some(file), Some(text)) = (memory(), folder.to_str()) {
        let _ = file.parent().map(fs::create_dir_all);
        let _ = fs::write(file, text);
    }
}

fn recall() -> Option<PathBuf> {
    let folder = PathBuf::from(fs::read_to_string(memory()?).ok()?);
    folder.is_dir().then_some(folder)
}

fn human(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{} MB", bytes / 1_000_000)
    }
}

fn ago(days: u64) -> String {
    match days {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..=59 => format!("{days} days ago"),
        _ => format!("{} months ago", days / 30),
    }
}

// Folder, z którego działa ta apka, nie może zostać usunięty.
fn in_use(path: &Path) -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.starts_with(path))
}

#[derive(Default, PartialEq, Clone, Copy)]
enum Tab {
    #[default]
    All,
    Old,
    Node,
    Rust,
}

#[derive(Default, PartialEq, Clone, Copy)]
enum Sort {
    #[default]
    Size,
    Oldest,
    Name,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Sort::Size => "Largest",
            Sort::Oldest => "Oldest",
            Sort::Name => "Name",
        }
    }
}

#[derive(Default)]
struct App {
    found: Vec<Item>,
    // Skanowanie idzie w osobnym wątku, żeby okno nie zamarzło.
    scanning: Option<Receiver<Msg>>,
    selected: HashSet<PathBuf>,
    errors: Vec<String>,
    moved: usize,
    // Opis trwającego usuwania.
    removing: Option<String>,
    confirm: bool,
    root: PathBuf,
    query: String,
    tab: Tab,
    sort: Sort,
}

impl App {
    // Najpierw usuwa `doomed` (może być puste), potem skanuje.
    fn start(&mut self, ctx: &egui::Context, doomed: Vec<PathBuf>) {
        let root = self.root.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        self.found.clear();
        self.selected.clear();
        self.errors.clear();
        self.moved = 0;
        self.scanning = Some(rx);
        thread::spawn(move || {
            let mut errors = Vec::new();
            for (done, path) in doomed.iter().enumerate() {
                let name = path.strip_prefix(&root).unwrap_or(path).display();
                let step = format!("{} of {}: {name}", done + 1, doomed.len());
                let _ = tx.send(Msg::Removing(step));
                ctx.request_repaint();
                errors.extend(remove(path));
            }
            // Liczy tylko to, co naprawdę zniknęło z dysku.
            let moved = doomed.iter().filter(|p| !p.exists()).count();
            let _ = tx.send(Msg::Removed(errors, moved));
            scan(&root, &tx);
            ctx.request_repaint();
        });
    }

    // Odbiera to, co wątek w tle zdążył już przysłać.
    fn receive(&mut self) {
        while let Some(rx) = &self.scanning {
            match rx.try_recv() {
                Ok(Msg::Removing(step)) => self.removing = Some(step),
                Ok(Msg::Removed(errors, moved)) => {
                    self.removing = None;
                    self.errors = errors;
                    self.moved = moved;
                }
                // Folderu, z którego działa apka, nie da się usunąć, więc go nie pokazujemy.
                Ok(Msg::Found(item)) if in_use(&item.path) => {}
                Ok(Msg::Found(item)) => {
                    // Lista zostaje posortowana od największych.
                    let at = self.found.partition_point(|i| i.bytes >= item.bytes);
                    self.found.insert(at, item);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.scanning = None,
            }
        }
    }

    // Czy folder pasuje do wybranej zakładki i wyszukiwarki.
    fn visible(&self, item: &Item) -> bool {
        let tab = match self.tab {
            Tab::All => true,
            Tab::Old => item.days >= OLD_DAYS,
            Tab::Node => item.path.ends_with("node_modules"),
            Tab::Rust => item.path.ends_with("target"),
        };
        let relative = item.path.strip_prefix(&self.root).unwrap_or(&item.path);
        tab && relative
            .to_string_lossy()
            .to_lowercase()
            .contains(&self.query.to_lowercase())
    }

    // Które foldery pokazać i w jakiej kolejności. `found` jest posortowane po rozmiarze.
    fn shown(&self) -> Vec<usize> {
        let mut shown: Vec<usize> = (0..self.found.len())
            .filter(|&i| self.visible(&self.found[i]))
            .collect();
        match self.sort {
            Sort::Size => {}
            Sort::Oldest => shown.sort_by_key(|&i| std::cmp::Reverse(self.found[i].days)),
            Sort::Name => shown.sort_by_cached_key(|&i| {
                let project = self.found[i].path.parent();
                let name = project.and_then(Path::file_name).unwrap_or_default();
                name.to_string_lossy().to_lowercase()
            }),
        }
        shown
    }

    fn select_visible(&mut self) {
        let paths: Vec<PathBuf> = self
            .found
            .iter()
            .filter(|item| self.visible(item))
            .map(|item| item.path.clone())
            .collect();
        self.selected.extend(paths);
    }

    fn selected_size(&self) -> String {
        let items = self.found.iter();
        human(
            items
                .filter(|i| self.selected.contains(&i.path))
                .map(|i| i.bytes)
                .sum(),
        )
    }

    // Wiersz jest rysowany ręcznie, więc cały jest jednym przyciskiem.
    fn row(&mut self, ui: &mut egui::Ui, index: usize) {
        let item = &mut self.found[index];
        if let Some(icon) = item.icon.take() {
            let name = item.path.to_string_lossy();
            item.texture = Some(ui.ctx().load_texture(name, icon, Default::default()));
        }
        let item = &self.found[index];
        let project = item.path.parent().unwrap_or(&item.path);
        let name = project.file_name().unwrap_or_default().to_string_lossy();
        let relative = item.path.strip_prefix(&self.root).unwrap_or(&item.path);
        let checked = self.selected.contains(&item.path);

        let size = egui::vec2(ui.available_width(), ROW);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, checked, name.as_ref())
        });
        let painter = ui.painter_at(rect);
        if checked {
            painter.rect_filled(rect, 10.0, SELECTED);
        } else if response.hovered() {
            painter.rect_filled(rect, 10.0, HOVER);
        }

        // Kółko wyboru: od razu widać, że wiersz można zaznaczyć.
        let c = egui::pos2(rect.left() + 20.0, rect.center().y);
        if checked {
            painter.circle_filled(c, 10.0, TEXT);
            let tick = vec![
                c + egui::vec2(-4.5, 0.0),
                c + egui::vec2(-1.5, 3.5),
                c + egui::vec2(4.5, -3.0),
            ];
            painter.add(egui::Shape::line(tick, egui::Stroke::new(2.0_f32, BG)));
        } else {
            let color = if response.hovered() { TEXT } else { MUTED };
            painter.circle_stroke(c, 9.0, egui::Stroke::new(1.5_f32, color));
        }

        let tile = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 61.0, rect.center().y),
            egui::vec2(34.0, 34.0),
        );
        if let Some(texture) = &item.texture {
            egui::Image::new(texture).rounding(8.0).paint_at(ui, tile);
        } else {
            let hash: usize = name.bytes().map(usize::from).sum();
            painter.rect_filled(tile, 11.0, TILES[hash % TILES.len()]);
            let letter = name.chars().next().unwrap_or('?').to_uppercase();
            painter.text(
                tile.center(),
                egui::Align2::CENTER_CENTER,
                letter,
                strong(15.0),
                egui::Color32::WHITE,
            );
        }

        let (top, bottom) = (rect.center().y - 9.0, rect.center().y + 10.0);
        let right = rect.right() - 12.0;
        painter.text(
            egui::pos2(right, top),
            egui::Align2::RIGHT_CENTER,
            human(item.bytes),
            strong(14.0),
            TEXT,
        );
        let color = if item.days >= OLD_DAYS { WARN } else { MUTED };
        painter.text(
            egui::pos2(right, bottom),
            egui::Align2::RIGHT_CENTER,
            ago(item.days),
            egui::FontId::proportional(11.5),
            color,
        );

        // Długie nazwy są przycinane, żeby nie wjechały na rozmiar.
        let mut text_area = rect;
        text_area.set_right(rect.right() - 110.0);
        let painter = ui.painter_at(text_area);
        let left = rect.left() + 89.0;
        painter.text(
            egui::pos2(left, top),
            egui::Align2::LEFT_CENTER,
            name.as_ref(),
            strong(14.0),
            TEXT,
        );
        painter.text(
            egui::pos2(left, bottom),
            egui::Align2::LEFT_CENTER,
            relative.display().to_string(),
            egui::FontId::proportional(11.5),
            MUTED,
        );

        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            if checked {
                self.selected.remove(&item.path);
            } else {
                self.selected.insert(item.path.clone());
            }
        }
    }

    // Nagłówek: tytuł, wyszukiwarka i zakładki.
    fn header(&mut self, ui: &mut egui::Ui, idle: bool) {
        ui.horizontal(|ui| {
            let total: u64 = self.found.iter().map(|i| i.bytes).sum();
            if !self.found.is_empty() {
                ui.label(bold(human(total), 24.0));
                ui.label(egui::RichText::new("to reclaim").size(15.0).color(MUTED));
            }
            // Przy pustej liście wystarcza jeden loader na środku.
            if !idle && !self.found.is_empty() {
                ui.add(egui::Spinner::new().size(14.0).color(MUTED));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(idle, pill("Choose folder", SURFACE, TEXT))
                    .clicked()
                {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        remember(&folder);
                        self.root = folder;
                        self.start(ui.ctx(), Vec::new());
                    }
                }
                if !self.root.as_os_str().is_empty()
                    && ui
                        .add_enabled(idle, pill("Rescan", BG, MUTED))
                        .on_hover_text(self.root.display().to_string())
                        .clicked()
                {
                    self.start(ui.ctx(), Vec::new());
                }
            });
        });
        if self.found.is_empty() {
            return;
        }
        ui.add_space(8.0);
        egui::Frame::none()
            .fill(SURFACE)
            .rounding(18.0)
            .inner_margin(egui::Margin::symmetric(14.0, 8.0))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Search projects")
                        .frame(false)
                        .desired_width(f32::INFINITY),
                );
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            // Wspólna wysokość, żeby zakładki i „Select shown” stały w jednej linii.
            ui.set_min_height(32.0);
            for (tab, label) in [
                (Tab::All, "All"),
                (Tab::Old, "Old"),
                (Tab::Node, "Node"),
                (Tab::Rust, "Rust"),
            ] {
                let active = self.tab == tab;
                let color = if active { TEXT } else { MUTED };
                let text = bold(label, 13.0).color(color);
                let response = ui.add(egui::Button::new(text).frame(false));
                if active {
                    let line = response.rect.bottom() + 3.0;
                    let stroke = egui::Stroke::new(2.0_f32, TEXT);
                    ui.painter().hline(response.rect.x_range(), line, stroke);
                }
                if response.clicked() {
                    self.tab = tab;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(pill("Select shown", BG, MUTED)).clicked() {
                    self.select_visible();
                }
                let title = bold(format!("Sort: {}", self.sort.label()), 13.0).color(MUTED);
                // Bez szarego tła, żeby wyglądał jak sąsiedni przycisk.
                ui.visuals_mut().widgets.inactive.weak_bg_fill = BG;
                let widgets = &mut ui.visuals_mut().widgets;
                widgets.open.weak_bg_fill = SURFACE;
                widgets.open.bg_stroke = egui::Stroke::NONE;
                widgets.hovered.bg_stroke = egui::Stroke::NONE;
                widgets.active.bg_stroke = egui::Stroke::NONE;
                ui.menu_button(title, |ui| {
                    ui.set_width(190.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (sort, text) in [
                        (Sort::Size, "Largest first"),
                        (Sort::Oldest, "Oldest first"),
                        (Sort::Name, "Name, A to Z"),
                    ] {
                        if menu_row(ui, text, self.sort == sort) {
                            self.sort = sort;
                            ui.close_menu();
                        }
                    }
                });
            });
        });
    }

    // Potwierdzenie na przyciemnionym tle. Esc i klik w tło anulują.
    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut accept = false;

        egui::Area::new(egui::Id::new("dim"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                let screen = ui.ctx().screen_rect();
                // Przechwytuje kliknięcia, żeby nie trafiały w listę pod spodem.
                cancel |= ui.allocate_rect(screen, egui::Sense::click()).clicked();
                let shade = egui::Color32::from_black_alpha(180);
                ui.painter().rect_filled(screen, 0.0, shade);
            });

        let card = egui::Frame::none()
            .fill(SURFACE)
            .stroke(egui::Stroke::new(1.0_f32, LINE))
            .rounding(18.0)
            .inner_margin(24.0);
        egui::Area::new(egui::Id::new("confirm"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                card.show(ui, |ui| {
                    ui.set_width(420.0);
                    let count = self.selected.len();
                    let noun = if count == 1 { "folder" } else { "folders" };
                    let title = format!("Move {count} {noun} to Recycle Bin?");
                    ui.label(bold(title, 18.0));
                    ui.add_space(12.0);
                    ui.label(bold(self.selected_size(), 32.0));
                    let note = "freed after you empty the Recycle Bin";
                    ui.label(egui::RichText::new(note).color(MUTED));
                    ui.add_space(14.0);

                    egui::Frame::none()
                        .fill(BG)
                        .rounding(12.0)
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(220.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 10.0;
                                    // `found` jest posortowane od największych.
                                    for item in &self.found {
                                        if self.selected.contains(&item.path) {
                                            self.summary_line(ui, item);
                                        }
                                    }
                                });
                        });

                    ui.add_space(14.0);
                    let safety = "Your code stays. Run npm install or cargo build to restore.";
                    ui.label(egui::RichText::new(safety).size(12.0).color(MUTED));
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        accept = ui.add(pill("Move to Recycle Bin", TEXT, BG)).clicked();
                        cancel |= ui.add(pill("Cancel", LINE, TEXT)).clicked();
                    });
                });
            });

        if accept {
            self.confirm = false;
            let doomed = self.selected.iter().cloned().collect();
            self.start(ctx, doomed);
        } else if cancel {
            self.confirm = false;
        }
    }

    fn summary_line(&self, ui: &mut egui::Ui, item: &Item) {
        let relative = item.path.strip_prefix(&self.root).unwrap_or(&item.path);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(bold(human(item.bytes), 13.0));
                ui.add_space(12.0);
                // Długa ścieżka skraca się, zamiast wypychać rozmiar.
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(relative.display().to_string()).truncate());
                });
            });
        });
    }

    // Pływający pasek na dole: mówi, co zrobić, i trzyma przycisk usuwania.
    fn footer(&mut self, ui: &mut egui::Ui, idle: bool) {
        if self.moved > 0 {
            let text = format!(
                "Moved to Recycle Bin: {}. Empty it to free the space.",
                self.moved
            );
            ui.label(egui::RichText::new(text).color(MUTED));
        }
        for error in &self.errors {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if self.found.is_empty() {
            return;
        }
        egui::Frame::none()
            .fill(SURFACE)
            .stroke(egui::Stroke::new(1.0_f32, LINE))
            .rounding(24.0)
            .inner_margin(egui::Margin {
                left: 18.0,
                right: 6.0,
                top: 6.0,
                bottom: 6.0,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Bez tego tekst przykleja się do góry paska.
                    ui.set_min_height(32.0);
                    let any = !self.selected.is_empty();
                    if any {
                        let count = format!("Selected: {}", self.selected.len());
                        ui.label(bold(count, 14.0));
                        ui.label(egui::RichText::new(self.selected_size()).color(MUTED));
                    } else {
                        let hint = "Click to select. Your code stays untouched.";
                        ui.label(egui::RichText::new(hint).color(MUTED));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(idle && any, pill("Move to Recycle Bin", TEXT, BG))
                            .clicked()
                        {
                            self.confirm = true;
                        }
                        if any && ui.add(pill("Clear", SURFACE, MUTED)).clicked() {
                            self.selected.clear();
                        }
                    });
                });
            });
    }
}

// Wiersz menu: cały klikalny, wybrany ma ptaszek.
fn menu_row(ui: &mut egui::Ui, text: &str, chosen: bool) -> bool {
    let size = egui::vec2(ui.available_width(), 34.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, chosen, text)
    });
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 8.0, LINE);
    }
    painter.text(
        rect.left_center() + egui::vec2(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        strong(13.0),
        if chosen { TEXT } else { MUTED },
    );
    if chosen {
        let c = rect.right_center() - egui::vec2(18.0, 0.0);
        let tick = vec![
            c + egui::vec2(-4.5, 0.0),
            c + egui::vec2(-1.5, 3.5),
            c + egui::vec2(4.5, -3.0),
        ];
        painter.add(egui::Shape::line(tick, egui::Stroke::new(2.0_f32, TEXT)));
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn strong(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

fn bold(text: impl Into<String>, size: f32) -> egui::RichText {
    egui::RichText::new(text).font(strong(size)).color(TEXT)
}

// Zaokrąglony przycisk w kształcie pastylki.
fn pill(text: &str, fill: egui::Color32, color: egui::Color32) -> egui::Button<'static> {
    egui::Button::new(bold(text, 13.0).color(color))
        .fill(fill)
        .rounding(18.0)
        .min_size(egui::vec2(0.0, 32.0))
}

fn style(ctx: &egui::Context) {
    // Systemowe czcionki Windowsa; gdy ich brak, zostaje czcionka egui.
    let mut fonts = egui::FontDefinitions::default();
    let fallback = fonts.families[&egui::FontFamily::Proportional].clone();
    for (family, file) in [
        (egui::FontFamily::Proportional, "segoeui.ttf"),
        (egui::FontFamily::Name("bold".into()), "seguisb.ttf"),
    ] {
        let list = fonts
            .families
            .entry(family)
            .or_insert_with(|| fallback.clone());
        if let Ok(bytes) = fs::read(Path::new(r"C:/Windows/Fonts").join(file)) {
            fonts
                .font_data
                .insert(file.into(), egui::FontData::from_owned(bytes));
            list.insert(0, file.into());
        }
    }
    ctx.set_fonts(fonts);

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = egui::Stroke::new(1.0_f32, LINE);
    visuals.window_rounding = 16.0.into();
    visuals.menu_rounding = 12.0.into();
    // Płasko: bez cieni pod menu i okienkami.
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.extreme_bg_color = SURFACE;
    visuals.selection.bg_fill = LINE;
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
    ] {
        widget.rounding = 10.0.into();
    }
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.button_padding = egui::vec2(14.0, 6.0);
        style.spacing.menu_margin = egui::Margin::same(6.0);
        // Wąski pasek przewijania o stałej szerokości, z własnym miejscem obok treści.
        style.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 6.0,
            floating_width: 6.0,
            floating_allocated_width: 16.0,
            bar_outer_margin: 0.0,
            dormant_handle_opacity: 0.5,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            ..egui::style::ScrollStyle::floating()
        };
        style.spacing.item_spacing = egui::vec2(8.0, 4.0);
    });
}

impl eframe::App for App {
    // Przy skalowaniu między sekcjami zostaje szczelina na 1 px; ma mieć kolor tła.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        if self.scanning.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let idle = self.scanning.is_none();

        let side = ((ctx.screen_rect().width() - MAX_WIDTH) / 2.0).max(20.0);
        let bar = egui::Frame::none()
            .fill(BG)
            .inner_margin(egui::Margin::symmetric(side, 14.0));
        egui::TopBottomPanel::top("top")
            .frame(bar)
            .show_separator_line(false)
            .show(ctx, |ui| self.header(ui, idle));
        if !self.found.is_empty() || self.moved > 0 || !self.errors.is_empty() {
            egui::TopBottomPanel::bottom("bottom")
                .frame(bar)
                .show_separator_line(false)
                .show(ctx, |ui| self.footer(ui, idle));
        }

        let body = egui::Frame::none()
            .fill(BG)
            .inner_margin(egui::Margin::symmetric(side - 8.0, 0.0));
        egui::CentralPanel::default().frame(body).show(ctx, |ui| {
            let shown = self.shown();
            if let Some(step) = &self.removing {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() / 3.0);
                    ui.spinner();
                    ui.label(bold("Moving to Recycle Bin…", 18.0));
                    ui.label(step);
                    ui.weak("Large folders can take a while. Keep the app open.");
                });
            } else if !idle && self.found.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() / 3.0);
                    ui.add(egui::Spinner::new().size(24.0).color(MUTED));
                    ui.add_space(8.0);
                    ui.label(bold("Scanning projects…", 16.0));
                    let folder = self.root.display().to_string();
                    ui.label(egui::RichText::new(folder).color(MUTED));
                });
            } else if shown.is_empty() {
                ui.centered_and_justified(|ui| {
                    let text = if self.root.as_os_str().is_empty() {
                        "Choose your projects folder to start."
                    } else if self.found.is_empty() {
                        "Nothing to clean in this folder."
                    } else {
                        "No matches."
                    };
                    ui.label(egui::RichText::new(text).color(MUTED))
                });
            } else {
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        for index in shown {
                            self.row(ui, index);
                        }
                    });
            }
        });

        if self.confirm {
            self.confirm_dialog(ctx);
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([820.0, 640.0])
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .expect("assets/icon.png jest wbudowany w program"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "Unbloat",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_zoom_factor(1.1);
            style(&cc.egui_ctx);
            let mut app = App::default();
            // Skanuje folder z `unbloat <folder>` albo ten wybrany ostatnio.
            let arg = std::env::args_os().nth(1).map(PathBuf::from);
            if let Some(folder) = arg.or_else(recall) {
                app.root = folder;
                app.start(&cc.egui_ctx, Vec::new());
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_rebuildable_folders() {
        let root = std::env::temp_dir().join(format!("unbloat-test-{}", std::process::id()));
        fs::create_dir_all(root.join("web/node_modules")).unwrap();
        fs::create_dir_all(root.join("zdjecia/target")).unwrap();
        fs::write(root.join("web/package.json"), "{}").unwrap();
        fs::create_dir_all(root.join("web/.next/node_modules")).unwrap();
        fs::write(root.join("web/.next/package.json"), "{}").unwrap();
        fs::write(root.join("web/node_modules/a.js"), "12345").unwrap();

        fs::create_dir_all(root.join("web/build")).unwrap();
        image::RgbaImage::new(256, 256)
            .save(root.join("web/build/icon.png"))
            .unwrap();

        let (tx, rx) = channel();
        scan(&root, &tx);
        drop(tx);
        let found: Vec<Item> = rx
            .iter()
            .filter_map(|msg| match msg {
                Msg::Found(item) => Some(item),
                Msg::Removing(_) | Msg::Removed(..) => None,
            })
            .collect();
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, root.join("web/node_modules"));
        assert_eq!((found[0].bytes, found[0].days), (5, 0));
        assert_eq!(found[0].icon.as_ref().unwrap().size, [96, 96]);
    }

    #[test]
    fn click_on_row_toggles_selection() {
        let ctx = egui::Context::default();
        style(&ctx);
        let mut app = App::default();
        let path = PathBuf::from("web/node_modules");
        app.found.push(Item {
            path: path.clone(),
            bytes: 5,
            days: 0,
            icon: None,
            texture: None,
        });
        // Punkt w środku wiersza, z dala od pola wyboru.
        let pos = egui::pos2(300.0, 30.0);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut frame = |events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.row(ui, 0));
            });
            app.selected.contains(&path)
        };

        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![button(true)]);
        assert!(frame(vec![button(false)]));
        frame(vec![button(true)]);
        assert!(!frame(vec![button(false)]));
    }

    #[test]
    fn sorts_shown_folders() {
        let item = |name: &str, bytes, days| Item {
            path: PathBuf::from(name).join("node_modules"),
            bytes,
            days,
            icon: None,
            texture: None,
        };
        let mut app = App {
            found: vec![item("beta", 9, 1), item("Alpha", 5, 3), item("gamma", 1, 7)],
            ..Default::default()
        };
        assert_eq!(app.shown(), [0, 1, 2]);
        app.sort = Sort::Oldest;
        assert_eq!(app.shown(), [2, 1, 0]);
        app.sort = Sort::Name;
        assert_eq!(app.shown(), [1, 0, 2]);
    }
}
