//! Files dropped on the window from the system's file manager: they are
//! copied into the project, into the folder under the pointer, and placed
//! in the level if they were dropped on its view.
//!
//! Whatever can take files says so with [`Import::spot`] in every frame.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Frame, Key, Margin, Panel, Pos2, Rect, Ui};

use crate::editor::{Editor, Request};
use crate::files::{copy_file, split};
use crate::literals::{Lang, literals};
use crate::log::Level as Weight;
use crate::theme::theme;
use crate::{icons, trash, widgets};

/// Where dropped files go.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A folder of the assets.
    Folder(String),
    /// The view of this level.
    Level(String),
}

/// One dropped file with those it needs, or a folder with all in it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Bundle {
    /// What it is called in the project.
    name: String,
    /// Each file, and what it becomes in the project.
    files: Vec<(PathBuf, String)>,
}

/// What a drop comes to.
#[derive(Debug, Default)]
struct Plan {
    bundles: Vec<Bundle>,
    /// Names that other files have already.
    taken: BTreeSet<String>,
    /// Why some were left out.
    refused: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Replace,
    KeepBoth,
}

struct Done {
    /// What the dropped things are called in the project.
    names: Vec<String>,
    copied: usize,
    problems: Vec<String>,
    /// It was cancelled before the end.
    stopped: bool,
}

enum News {
    Plan(Plan),
    Done(Done),
}

struct Job {
    target: Target,
    /// Where they were dropped on a view.
    at: Option<Pos2>,
    news: Receiver<News>,
    /// The answer of the thread that asks; `None` while it works.
    plan: Option<Plan>,
    done: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    all: usize,
    /// When it began, in seconds.
    since: f64,
}

/// Files that came in and are to be placed in a level's view.
pub struct Arrived {
    pub level: String,
    pub at: Pos2,
    pub names: Vec<String>,
}

#[derive(Default)]
pub struct Import {
    /// What takes files in this frame, and what did in the last one.
    spots: RefCell<Vec<(Rect, Target)>>,
    before: Vec<(Rect, Target)>,
    /// The folder the Files panel shows: for what is dropped elsewhere.
    pub folder: String,
    /// Files held over the window.
    held: usize,
    at: Option<Pos2>,
    /// Dropped, but where isn't known yet; since when.
    dropped: Vec<PathBuf>,
    since: f64,
    jobs: Vec<Job>,
    /// What of the last ones couldn't be added, until it was read.
    failed: Vec<String>,
    pub arrived: Vec<Arrived>,
}

impl Import {
    /// Files can be dropped on `rect` in this frame.
    pub fn spot(&self, rect: Rect, target: Target) {
        self.spots.borrow_mut().push((rect, target));
    }

    fn target_at(&self, at: Option<Pos2>) -> Target {
        let under = self
            .before
            .iter()
            .filter(|(rect, _)| at.is_some_and(|at| rect.contains(at)));
        // The smallest is the one on top: a folder in the panel.
        let smallest = under.min_by(|a, b| a.0.area().total_cmp(&b.0.area()));
        smallest.map_or_else(|| Target::Folder(self.folder.clone()), |(_, target)| target.clone())
    }

    /// What files that are held over the window would go to.
    pub fn over(&self) -> Option<(usize, Target)> {
        (self.held > 0).then(|| (self.held, self.target_at(self.at)))
    }

    /// How many files are copied, of how many.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let copying = self.jobs.iter().filter(|j| j.all > 0);
        copying
            .map(|j| (j.done.load(Ordering::Relaxed), j.all))
            .reduce(|a, b| (a.0 + b.0, a.1 + b.1))
    }

    pub fn is_busy(&self) -> bool {
        !self.dropped.is_empty() || self.jobs.iter().any(|j| j.plan.is_none())
    }
}

/// Takes in what is dragged and dropped; once a frame, before the panels.
pub fn update(ctx: &egui::Context, editor: &mut Editor) {
    let import = &mut editor.import;
    import.before = std::mem::take(import.spots.get_mut());
    let mut pasted = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain(|event| {
            if let egui::Event::PasteImage(image) = event {
                pasted.push(image.clone());
            }
            !matches!(event, egui::Event::PasteImage(_))
        });
    });
    // Not while a name is typed.
    for image in pasted.into_iter().filter(|_| !ctx.text_edit_focused()) {
        paste(ctx, editor, image);
    }
    let import = &mut editor.import;
    let (held, dropped, now, moved) = ctx.input(|i| {
        let files = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf());
        let moved = i.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_)));
        (i.raw.hovered_files.len(), files.collect::<Vec<_>>(), i.time, moved)
    });
    import.held = held;
    if held > 0 {
        import.at = pointer(ctx);
        // The system says nothing while they are moved about.
        ctx.request_repaint();
    }
    if !dropped.is_empty() {
        import.dropped.extend(dropped);
        import.since = now;
    }
    if !import.dropped.is_empty() {
        // Some systems tell where the pointer is only after the drop.
        let sure = cfg!(target_os = "macos") || moved || now - import.since > 0.25;
        if sure {
            let files = std::mem::take(&mut import.dropped);
            let at = pointer(ctx);
            let target = import.target_at(at);
            begin(ctx, editor, files, target, at);
        } else {
            ctx.request_repaint();
        }
    }
    hear(ctx, editor);
}

/// Where the pointer is. The system keeps that to itself while files are
/// dragged over the window; macOS can be asked.
fn pointer(ctx: &egui::Context) -> Option<Pos2> {
    #[cfg(target_os = "macos")]
    if let Some(at) = pointer_on_screen(ctx) {
        return Some(at);
    }
    ctx.input(|i| i.pointer.latest_pos())
}

#[cfg(target_os = "macos")]
fn pointer_on_screen(ctx: &egui::Context) -> Option<Pos2> {
    use objc2_app_kit::{NSEvent, NSScreen};
    let window = ctx.input(|i| i.viewport().inner_rect)?;
    let main = objc2::MainThreadMarker::new()?;
    // Counted up from the bottom of the first screen.
    let height = NSScreen::screens(main).firstObject()?.frame().size.height;
    let at = NSEvent::mouseLocation();
    let at = Pos2::new(at.x as f32, (height - at.y) as f32) / ctx.zoom_factor();
    Some(at - window.min.to_vec2())
}

fn begin(ctx: &egui::Context, editor: &mut Editor, files: Vec<PathBuf>, target: Target, at: Option<Pos2>) {
    let Some(project) = &editor.project else {
        // A project dropped on the start screen.
        if let Some(folder) = files.iter().find(|f| f.join("Cargo.toml").is_file()) {
            editor.request(Request::OpenProject(folder.clone()));
        } else {
            editor.toast(Weight::Info, "Open a project first, then drop the files on it");
        }
        return;
    };
    let folder = match &target {
        Target::Folder(folder) => folder.clone(),
        Target::Level(_) => editor.import.folder.clone(),
    };
    let (send, news) = channel();
    let assets = project.assets_folder();
    let now = ctx.input(|i| i.time);
    let ctx = ctx.clone();
    let look = move || {
        let _ = send.send(News::Plan(plan(&files, &folder, &assets)));
        ctx.request_repaint();
    };
    if std::thread::Builder::new().name("import".into()).spawn(look).is_ok() {
        editor.import.jobs.push(Job {
            target,
            at,
            news,
            plan: None,
            done: Arc::default(),
            stop: Arc::default(),
            all: 0,
            since: now,
        });
    }
}

/// Goes on with what the threads found and did.
fn hear(ctx: &egui::Context, editor: &mut Editor) {
    let Some(assets) = editor.project.as_ref().map(crate::project::Project::assets_folder) else {
        editor.import.jobs.clear();
        return;
    };
    let mut finished = Vec::new();
    editor.import.jobs.retain_mut(|job| match job.news.try_recv() {
        Ok(News::Plan(plan)) => {
            if plan.taken.is_empty() {
                copy(ctx, job, plan, Answer::Replace, &assets);
            } else {
                job.plan = Some(plan);
            }
            true
        }
        Ok(News::Done(done)) => {
            finished.push((job.target.clone(), job.at, done));
            false
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => true,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => job.plan.is_some(),
    });
    for (target, at, done) in finished {
        if let Some(project) = &mut editor.project {
            project.rescan();
        }
        match done.problems.as_slice() {
            [] => {}
            [one] => editor.toast(Weight::Warn, one.clone()),
            _ => editor.import.failed.extend(done.problems),
        }
        if done.stopped {
            let text = format!("Cancelled: {} files were copied before that", done.copied);
            editor.toast(Weight::Info, text);
        }
        let Some(first) = done.names.first().cloned() else {
            continue;
        };
        if done.copied > 0 && !done.stopped {
            let many = done.copied;
            let what = if many == 1 {
                "1 file".to_string()
            } else {
                format!("{many} files")
            };
            let folder = first.rsplit_once('/').map_or("the assets folder", |(folder, _)| folder);
            editor.toast(Weight::Info, format!("{what} added to {folder}"));
        }
        editor.show_in_files = Some(first);
        if let (Target::Level(level), Some(at)) = (target, at) {
            let names = done.names;
            editor.import.arrived.push(Arrived { level, at, names });
        }
    }
}

/// Copies what `plan` says on a thread of its own.
fn copy(ctx: &egui::Context, job: &mut Job, plan: Plan, answer: Answer, assets: &Path) {
    let (send, news) = channel();
    job.news = news;
    job.all = plan.bundles.iter().map(|b| b.files.len()).sum();
    job.since = ctx.input(|i| i.time);
    let (done, stop) = (job.done.clone(), job.stop.clone());
    let (assets, ctx) = (assets.to_path_buf(), ctx.clone());
    let work = move || {
        let _ = send.send(News::Done(carry_out(plan, answer, &assets, &done, &stop)));
        ctx.request_repaint();
    };
    let _ = std::thread::Builder::new().name("import".into()).spawn(work);
}

fn carry_out(plan: Plan, answer: Answer, assets: &Path, count: &AtomicUsize, stop: &AtomicBool) -> Done {
    let mut done = Done {
        names: Vec::new(),
        copied: 0,
        problems: plan.refused,
        stopped: false,
    };
    for bundle in plan.bundles {
        // A model is copied with its images or not at all.
        if stop.load(Ordering::Relaxed) && bundle.files.len() < MANY {
            done.stopped = true;
            break;
        }
        let taken = bundle.files.iter().any(|(_, name)| plan.taken.contains(name));
        let bundle = if taken && answer == Answer::KeepBoth {
            beside(&bundle, assets)
        } else {
            bundle
        };
        let mut whole = true;
        for (from, name) in &bundle.files {
            if bundle.files.len() >= MANY && stop.load(Ordering::Relaxed) {
                done.stopped = true;
                return done;
            }
            let to = assets.join(name);
            count.fetch_add(1, Ordering::Relaxed);
            if is_same(from, &to) {
                continue;
            }
            // What is replaced can be had back.
            let old = if to.exists() {
                trash::put(std::slice::from_ref(&to))
            } else {
                Ok(())
            };
            match old.and_then(|()| copy_file(from, &to).map_err(|e| e.to_string())) {
                Ok(()) => done.copied += 1,
                Err(why) => {
                    whole = false;
                    done.problems.push(format!("{name} wasn't copied: {why}"));
                }
            }
        }
        if whole {
            done.names.push(bundle.name);
        }
    }
    done
}

/// The bundle under names that are free: a file with a number, more than
/// one in a folder with a number, so that they still find each other.
fn beside(bundle: &Bundle, assets: &Path) -> Bundle {
    let title = bundle.name.rsplit('/').next().unwrap_or(&bundle.name);
    let parent = bundle.name.strip_suffix(title).unwrap_or("");
    let folder = bundle
        .files
        .iter()
        .all(|(_, name)| name.starts_with(&format!("{}/", bundle.name)));
    let (stem, ending) = if folder { (title, "") } else { split(title) };
    let alone = !folder && bundle.files.len() == 1;
    let free = |ending: &str| {
        let names = (2..).map(|n| format!("{parent}{stem}-{n}{ending}"));
        let mut free = names.filter(|name| !assets.join(name).exists());
        free.next().unwrap_or_default()
    };
    if alone {
        let name = free(ending);
        return Bundle {
            files: vec![(bundle.files[0].0.clone(), name.clone())],
            name,
        };
    }
    let new = free("");
    let old = if folder {
        format!("{}/", bundle.name)
    } else {
        parent.to_string()
    };
    let into = |name: &str| format!("{new}/{}", name.strip_prefix(&old).unwrap_or(name));
    Bundle {
        name: if folder { new.clone() } else { into(&bundle.name) },
        files: bundle
            .files
            .iter()
            .map(|(from, name)| (from.clone(), into(name)))
            .collect(),
    }
}

/// Looks at dropped `files` that are to go into `folder`.
fn plan(files: &[PathBuf], folder: &str, assets: &Path) -> Plan {
    let mut plan = Plan::default();
    let at_top = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    let real_assets = assets.canonicalize().unwrap_or_else(|_| assets.to_path_buf());
    let mut known: BTreeSet<String> = BTreeSet::new();
    let mut bundles: Vec<Bundle> = Vec::new();
    for file in files {
        // One of the project's own is there already.
        let real = file.canonicalize().unwrap_or_else(|_| file.clone());
        if let Ok(own) = real.strip_prefix(&real_assets)
            && let Some(name) = slashes(own)
        {
            let files = Vec::new();
            bundles.push(Bundle { name, files });
            continue;
        }
        let Some(title) = file.file_name().and_then(|n| n.to_str()) else {
            plan.refused.push(format!("{}: its name can't be read", file.display()));
            continue;
        };
        let name = format!("{at_top}{title}");
        let mut bundle = Bundle {
            name: name.clone(),
            files: Vec::new(),
        };
        if file.is_dir() {
            walk(file, &name, 0, &mut bundle.files, &mut plan.refused);
        } else if let Some(why) = refuse(title) {
            plan.refused.push(why);
        } else {
            bundle.files.push((file.clone(), name));
            companions(file, &at_top, &mut bundle.files);
        }
        if !bundle.files.is_empty() {
            bundles.push(bundle);
        }
    }
    // The picture that came with its model is not one of its own.
    bundles.sort_by_key(|b| std::cmp::Reverse(b.files.len()));
    for mut bundle in bundles {
        let whole = bundle.files.is_empty();
        bundle.files.retain(|(_, name)| known.insert(name.clone()));
        if whole
            || bundle
                .files
                .iter()
                .any(|(_, name)| *name == bundle.name || name.starts_with(&bundle.name))
        {
            plan.bundles.push(bundle);
        }
    }
    let order = |b: &Bundle| {
        files
            .iter()
            .position(|f| f.file_name().is_some_and(|n| b.name.ends_with(&*n.to_string_lossy())))
    };
    plan.bundles.sort_by_key(order);
    for (from, name) in plan.bundles.iter().flat_map(|b| &b.files) {
        let to = assets.join(name);
        if to.exists() && !is_same(from, &to) {
            plan.taken.insert(name.clone());
        }
    }
    plan
}

fn slashes(path: &Path) -> Option<String> {
    let parts = path.components().map(|part| match part {
        Component::Normal(name) => name.to_str(),
        _ => None,
    });
    Some(parts.collect::<Option<Vec<_>>>()?.join("/"))
}

fn walk(folder: &Path, name: &str, depth: usize, files: &mut Vec<(PathBuf, String)>, refused: &mut Vec<String>) {
    /// More than anybody has folders in each other.
    const DEEP: usize = 32;
    let mut entries: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let Ok(title) = entry.file_name().into_string() else {
            continue;
        };
        if title.starts_with('.') || depth > DEEP {
            continue;
        }
        let (path, name) = (entry.path(), format!("{name}/{title}"));
        // Links may lead anywhere: only a file at their end counts.
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk(&path, &name, depth + 1, files, refused),
            Ok(_) if path.is_file() => match refuse(&title) {
                Some(why) => refused.push(why),
                None => files.push((path, name)),
            },
            _ => {}
        }
    }
}

/// The files a model or a map names, from beside it.
fn companions(file: &Path, at_top: &str, files: &mut Vec<(PathBuf, String)>) {
    let mut open = vec![file.to_path_buf()];
    let Some(folder) = file.parent() else { return };
    while let Some(next) = open.pop() {
        let ending = next.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if !["gltf", "tmx", "tmj", "tsx", "tsj", "ldtk"].contains(&ending.as_str()) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&next) else { continue };
        let Some(lang) = Lang::of(&next.to_string_lossy()) else {
            continue;
        };
        for literal in literals(&bytes, lang) {
            let text = literal.text.replace("%20", " ");
            let path = Path::new(&text);
            let plain = !text.is_empty()
                && path
                    .components()
                    .all(|p| matches!(p, Component::Normal(_) | Component::CurDir));
            let there = next.parent().unwrap_or(folder).join(path);
            if !plain || !there.is_file() {
                continue;
            }
            let own = there
                .strip_prefix(folder)
                .ok()
                .map(|p| p.components().filter(|c| *c != Component::CurDir).collect::<PathBuf>());
            let Some(name) = own.as_deref().and_then(slashes) else {
                continue;
            };
            let name = format!("{at_top}{name}");
            if !files.iter().any(|(_, n)| *n == name) {
                files.push((there.clone(), name));
                open.push(there);
            }
        }
    }
}

/// What to do instead with a file the engine can't read.
fn refuse(title: &str) -> Option<String> {
    let ending = title.rsplit_once('.')?.1.to_lowercase();
    let instead = match ending.as_str() {
        "psd" | "psb" | "xcf" | "kra" | "clip" | "svg" | "ai" | "gif" | "bmp" | "tga" | "tif" | "tiff" | "heic"
        | "avif" => "save it as a .png",
        "blend" => "export it from Blender as glTF (.glb)",
        "fbx" | "obj" | "dae" | "3ds" | "max" | "ma" | "mb" | "stl" | "usd" | "usdz" => {
            "open it in Blender and export it as glTF (.glb)"
        }
        "aif" | "aiff" | "m4a" | "aac" | "wma" | "opus" => "save it as .ogg or .wav",
        "zip" | "rar" | "7z" => "unpack it first",
        _ => return None,
    };
    Some(format!("Ponko can't read {title}: {instead}"))
}

fn is_same(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let size = |p: &Path| p.metadata().ok().filter(std::fs::Metadata::is_file).map(|m| m.len());
    if size(a).is_none() || size(a) != size(b) {
        return false;
    }
    let (Ok(mut a), Ok(mut b)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let (mut one, mut other) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let Ok(count) = a.read(&mut one) else { return false };
        if b.read_exact(&mut other[..count]).is_err() || one[..count] != other[..count] {
            return false;
        }
        if count == 0 {
            return true;
        }
    }
}

/// More files than this are a folder of things of their own, which can be
/// left half copied.
const MANY: usize = 24;

/// Adds an image from the clipboard: to the folder under the pointer, or
/// placed in the level there.
fn paste(ctx: &egui::Context, editor: &mut Editor, image: Arc<egui::ColorImage>) {
    let at = ctx.input(|i| i.pointer.latest_pos());
    let target = editor.import.target_at(at);
    let Some(project) = &editor.project else { return };
    let folder = match &target {
        Target::Folder(folder) => folder,
        Target::Level(_) => &editor.import.folder,
    };
    let name = project.free_name(folder, "pasted", ".png");
    let (send, news) = channel();
    let (file, now, ctx) = (project.file(&name), ctx.input(|i| i.time), ctx.clone());
    let work = move || {
        let wrote = png(&image).and_then(|bytes| crate::settings::write_bytes(&file, &bytes));
        let (names, problems) = match wrote {
            Ok(()) => (vec![name], Vec::new()),
            Err(why) => (Vec::new(), vec![format!("The image wasn't added: {why}")]),
        };
        let _ = send.send(News::Done(Done {
            copied: names.len(),
            names,
            problems,
            stopped: false,
        }));
        ctx.request_repaint();
    };
    if std::thread::Builder::new().name("paste".into()).spawn(work).is_ok() {
        editor.import.jobs.push(Job {
            target,
            at,
            news,
            plan: None,
            done: Arc::default(),
            stop: Arc::default(),
            all: 1,
            since: now,
        });
    }
}

fn png(image: &egui::ColorImage) -> std::io::Result<Vec<u8>> {
    let pixels = image.pixels.iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let [width, height] = image.size.map(|side| side as u32);
    let image = image::RgbaImage::from_raw(width, height, pixels);
    let image = image.ok_or_else(|| std::io::Error::other("it is damaged"))?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    let wrote = image.write_to(&mut bytes, image::ImageFormat::Png);
    wrote.map_err(std::io::Error::other)?;
    Ok(bytes.into_inner())
}

/// How far the copying is, if it takes a while, and what of it failed.
fn progress(ui: &mut Ui, editor: &mut Editor) {
    let now = ui.input(|i| i.time);
    let slow = editor.import.jobs.iter().any(|j| j.all > 1 && now - j.since > 0.4);
    if let Some((done, all)) = editor.import.progress().filter(|_| slow) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        let t = theme(ui);
        let frame = Frame::new().fill(t.selected).inner_margin(Margin::symmetric(14, 8));
        let panel = Panel::top("import progress").frame(frame).show_separator_line(false);
        panel.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Copying {done} of {all} files"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cancel").on_hover_text("What was copied stays").clicked() {
                        for job in &editor.import.jobs {
                            job.stop.store(true, Ordering::Relaxed);
                        }
                    }
                    let bar = egui::ProgressBar::new(done as f32 / all.max(1) as f32);
                    ui.add(bar.desired_height(4.0).fill(t.accent));
                });
            });
        });
    } else if editor.import.jobs.iter().any(|j| j.all > 1) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    if editor.import.failed.is_empty() {
        return;
    }
    let failed = &editor.import.failed;
    let mut closes = false;
    let away = widgets::modal(ui.ctx(), "import failed", 460.0, |ui| {
        let t = theme(ui);
        ui.label(egui::RichText::new(format!("{} files weren't added", failed.len())).font(crate::theme::medium(15.0)));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            for why in failed {
                ui.label(egui::RichText::new(why).color(t.text_dim));
            }
        });
        ui.add_space(10.0);
        let room = egui::vec2(ui.available_width(), crate::theme::space::ROW + 4.0);
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(room, layout, |ui| {
            closes = widgets::main_button(ui, "", "Close").clicked();
            if widgets::button(ui, icons::COPY, "Copy the list").clicked() {
                ui.ctx().copy_text(failed.join("\n"));
            }
        });
    });
    if closes || away {
        editor.import.failed.clear();
    }
}

/// The question what to do with files that are there already, and how far
/// the copying is.
pub fn question(ui: &mut Ui, editor: &mut Editor) {
    progress(ui, editor);
    let Some(at) = editor.import.jobs.iter().position(|j| j.plan.is_some()) else {
        return;
    };
    let Some(plan) = &editor.import.jobs[at].plan else {
        return;
    };
    let t = theme(ui);
    let all: usize = plan.bundles.iter().map(|b| b.files.len()).sum();
    let first = plan.taken.first().cloned().unwrap_or_default();
    let text = match plan.taken.len() {
        1 => format!("There is another {first} already."),
        many => format!("{many} of {all} files are there already, as {first}."),
    };
    let mut answer = None;
    let frame = Frame::new().fill(t.selected).inner_margin(Margin::symmetric(14, 8));
    Panel::top("import question")
        .frame(frame)
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(widgets::icon(icons::WARNING_CIRCLE).color(t.accent));
                ui.label(text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::main_button(ui, "", "Keep both").clicked() {
                        answer = Some(Some(Answer::KeepBoth));
                    }
                    let replace = ui.button("Replace").on_hover_text("The old ones go to the trash");
                    if replace.clicked() {
                        answer = Some(Some(Answer::Replace));
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        answer = Some(None);
                    }
                });
            });
        });
    let assets = editor.project.as_ref().map(crate::project::Project::assets_folder);
    let (Some(answer), Some(assets)) = (answer, assets) else {
        return;
    };
    let job = &mut editor.import.jobs[at];
    match (answer, job.plan.take()) {
        (Some(answer), Some(plan)) => copy(ui.ctx(), job, plan, answer, &assets),
        _ => drop(editor.import.jobs.remove(at)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let root = crate::settings::folder().unwrap().join(name);
        let _ = std::fs::remove_dir_all(&root);
        for (file, text) in [
            ("from/crab.png", "a crab"),
            (
                "from/boat.gltf",
                r#"{"buffers":[{"uri":"boat.bin"}],"images":[{"uri":"skins/wood.png"}]}"#,
            ),
            ("from/boat.bin", "numbers"),
            ("from/skins/wood.png", "wood"),
            ("from/song.aiff", "la"),
            ("from/pack/a.png", "a"),
            ("from/pack/.hidden", "no"),
            ("assets/art/crab.png", "another crab"),
        ] {
            crate::settings::write_file(&root.join(file), text).unwrap();
        }
        root
    }

    fn names(plan: &Plan) -> Vec<&str> {
        plan.bundles
            .iter()
            .flat_map(|b| &b.files)
            .map(|(_, n)| n.as_str())
            .collect()
    }

    #[test]
    fn a_model_brings_its_parts_along_and_what_cannot_be_read_says_what_to_do() {
        let root = folder("import_parts");
        let from = |name: &str| root.join("from").join(name);
        let files = [from("boat.bin"), from("boat.gltf"), from("song.aiff"), from("pack")];
        let plan = plan(&files, "art", &root.join("assets"));
        assert_eq!(
            names(&plan),
            ["art/boat.gltf", "art/boat.bin", "art/skins/wood.png", "art/pack/a.png"]
        );
        let whole: Vec<&str> = plan.bundles.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(whole, ["art/boat.gltf", "art/pack"], "the parts are none of their own");
        assert_eq!(plan.refused, ["Ponko can't read song.aiff: save it as .ogg or .wav"]);
        assert!(plan.taken.is_empty());
    }

    #[test]
    fn a_file_that_is_there_is_never_lost() {
        let root = folder("import_taken");
        let assets = root.join("assets");
        let files = [root.join("from/crab.png")];
        let drop = || plan(&files, "art", &assets);
        assert_eq!(drop().taken.iter().collect::<Vec<_>>(), ["art/crab.png"]);
        let count = AtomicUsize::new(0);
        let done = carry_out(drop(), Answer::KeepBoth, &assets, &count, &AtomicBool::new(false));
        assert_eq!((done.names, done.copied), (vec!["art/crab-2.png".to_string()], 1));
        let read = |name: &str| std::fs::read_to_string(assets.join(name)).unwrap();
        assert_eq!(
            [read("art/crab.png"), read("art/crab-2.png")],
            ["another crab", "a crab"]
        );
        // Dropped again after that, only the one of another content asks.
        std::fs::rename(assets.join("art/crab-2.png"), assets.join("art/crab.png")).unwrap();
        let again = drop();
        assert!(again.taken.is_empty(), "it is the same file");
        assert_eq!(
            carry_out(again, Answer::Replace, &assets, &count, &AtomicBool::new(false)).copied,
            0
        );
        // One of the project's own is only shown.
        let own = plan(&[assets.join("art/crab.png")], "", &assets);
        assert_eq!(
            (own.bundles[0].name.as_str(), own.bundles[0].files.len()),
            ("art/crab.png", 0)
        );
    }

    #[test]
    fn a_model_that_stays_beside_another_keeps_its_parts() {
        let root = folder("import_beside");
        let assets = root.join("assets");
        let drop = || plan(&[root.join("from/boat.gltf")], "", &assets);
        let count = AtomicUsize::new(0);
        carry_out(drop(), Answer::Replace, &assets, &count, &AtomicBool::new(false));
        crate::settings::write_file(&assets.join("boat.bin"), "changed").unwrap();
        let done = carry_out(drop(), Answer::KeepBoth, &assets, &count, &AtomicBool::new(false));
        assert_eq!(done.names, ["boat-2/boat.gltf"]);
        assert!(assets.join("boat-2/skins/wood.png").is_file());
    }
}
