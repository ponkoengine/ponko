//! Packing and saving clips, on a thread of their own.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

use super::{ending, gif};
use crate::clips::{Clip, ClipSaved};
use crate::render::Screenshot;

/// Samples a second in a clip's sound.
pub(crate) const SAMPLE_RATE: u32 = 48_000;
/// How much the last seconds may take, packed.
const LAST_BYTES: usize = 160 << 20;
/// How many frames may wait to be packed.
const WAITING: usize = 6;

/// A recording that runs, on the game's side.
pub(super) struct Film {
    clip: Clip,
    /// Its frames' size: the first one's, whatever becomes of the window.
    pub(super) size: Option<[u32; 2]>,
    /// How many frames of the game there were.
    frame: u64,
    /// How many of those make one of the clip.
    every: u64,
    pub(super) ending: bool,
}

impl Film {
    pub(super) fn new(clip: Clip) -> Self {
        Self {
            clip,
            size: None,
            frame: 0,
            every: 1,
            ending: false,
        }
    }

    pub(super) fn clip(&self) -> &Clip {
        &self.clip
    }

    /// How many frames a second the game has meanwhile: the clip's, or a
    /// multiple of them, so that no tick shares a frame with another one.
    pub(super) fn frame_rate(&self, fixed_hz: f64) -> f64 {
        let fps = f64::from(self.clip.rate());
        fps * (fixed_hz / fps - 1e-6).ceil().max(1.0)
    }

    /// Whether the next frame of the game is one of the clip.
    pub(super) fn is_due(&mut self, fixed_hz: f64) -> bool {
        self.every = (self.frame_rate(fixed_hz) / f64::from(self.clip.rate())).round() as u64;
        !self.ending && self.frame.is_multiple_of(self.every)
    }

    /// A frame of the game was drawn.
    pub(super) fn went_on(&mut self) {
        self.frame += 1;
    }
}

/// A frame, packed.
pub(super) struct Kept {
    /// When it was drawn, in seconds.
    pub(super) time: f64,
    pub(super) size: [u32; 2],
    png: Vec<u8>,
}

impl Kept {
    pub(super) fn new(shot: &Screenshot, time: f64) -> Result<Self, String> {
        let mut png = Vec::new();
        write_png(&mut png, shot, png::Compression::Fastest)?;
        Ok(Self {
            time,
            size: [shot.width, shot.height],
            png,
        })
    }

    /// Its colors, row by row.
    pub(super) fn unpacked(&self) -> Result<Vec<[u8; 3]>, String> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(&self.png[..]))
            .read_info()
            .map_err(|e| e.to_string())?;
        let mut bytes = vec![0; reader.output_buffer_size().unwrap_or(0)];
        reader.next_frame(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes.as_chunks::<3>().0.to_vec())
    }
}

fn write_png(to: impl std::io::Write, shot: &Screenshot, how: png::Compression) -> Result<(), String> {
    let mut encoder = png::Encoder::new(to, shot.width, shot.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    encoder.set_compression(how);
    let rgb: Vec<u8> = shot
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|c| [c[0], c[1], c[2]])
        .collect();
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())
}

enum Work {
    /// One of the last seconds.
    Keep(Screenshot, f64),
    Limit(f64),
    SaveLast(PathBuf),
    Begin(Clip),
    Frame(Screenshot),
    Sound(Vec<[f32; 2]>),
    End,
}

/// What was saved, and a word about it.
type Said = (ClipSaved, String);

/// The game's side of the thread.
pub(super) struct Saver {
    send: Sender<Work>,
    said: Receiver<Said>,
    waiting: Arc<(Mutex<usize>, Condvar)>,
    thread: JoinHandle<()>,
}

impl Saver {
    pub(super) fn start() -> Self {
        let (send, work) = channel();
        let (say, said) = channel();
        let waiting = Arc::new((Mutex::new(0), Condvar::new()));
        let done = waiting.clone();
        let thread = std::thread::spawn(move || run(&work, &say, &done));
        Self {
            send,
            said,
            waiting,
            thread,
        }
    }

    fn work(&self, work: Work) {
        // Gone only after a panic, which was printed.
        let _ = self.send.send(work);
    }

    fn frames_waiting(&self) -> std::sync::MutexGuard<'_, usize> {
        self.waiting.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn limit(&self, seconds: f64) {
        self.work(Work::Limit(seconds));
    }

    /// Keeps one of the last frames, unless the thread can't keep up.
    pub(super) fn keep(&self, shot: Screenshot, time: f64) {
        let mut waiting = self.frames_waiting();
        if *waiting < WAITING {
            *waiting += 1;
            drop(waiting);
            self.work(Work::Keep(shot, time));
        }
    }

    pub(super) fn save_last(&self, path: PathBuf) {
        self.work(Work::SaveLast(path));
    }

    pub(super) fn begin(&self, clip: Clip) {
        self.work(Work::Begin(clip));
    }

    /// The recording's next frame; waits while too many wait.
    pub(super) fn frame(&self, shot: Screenshot) {
        let mut waiting = self.frames_waiting();
        while *waiting >= WAITING && !self.thread.is_finished() {
            let pause = std::time::Duration::from_millis(100);
            let again = self.waiting.1.wait_timeout(waiting, pause);
            waiting = again.unwrap_or_else(PoisonError::into_inner).0;
        }
        *waiting += 1;
        drop(waiting);
        self.work(Work::Frame(shot));
    }

    pub(super) fn sound(&self, samples: Vec<[f32; 2]>) {
        self.work(Work::Sound(samples));
    }

    pub(super) fn end(&self) {
        self.work(Work::End);
    }

    pub(super) fn saved(&self) -> Vec<Said> {
        self.said.try_iter().collect()
    }

    /// Waits until everything is saved.
    pub(super) fn finish(self) -> Vec<Said> {
        drop(self.send);
        let _ = self.thread.join();
        self.said.try_iter().collect()
    }
}

fn run(work: &Receiver<Work>, say: &Sender<Said>, waiting: &(Mutex<usize>, Condvar)) {
    let mut last: VecDeque<Arc<Kept>> = VecDeque::new();
    let mut seconds = f64::INFINITY;
    let mut film: Option<Recording> = None;
    let mut saving: Vec<JoinHandle<()>> = Vec::new();
    while let Ok(work) = work.recv() {
        let frame = matches!(work, Work::Keep(..) | Work::Frame(_));
        match work {
            Work::Keep(shot, time) => {
                // A frame that can't be packed is one that isn't there.
                last.extend(Kept::new(&shot, time).ok().map(Arc::new));
                trim(&mut last, seconds);
            }
            Work::Limit(now) => {
                seconds = now;
                trim(&mut last, seconds);
            }
            Work::SaveLast(path) => {
                // On another thread: the frames that come meanwhile are kept.
                let frames: Vec<_> = last.iter().cloned().collect();
                let say = say.clone();
                saving.retain(|s| !s.is_finished());
                saving.push(std::thread::spawn(move || {
                    let _ = say.send(said(path.clone(), save_last(&path, &frames)));
                }));
            }
            Work::Begin(clip) => film = Some(Recording::new(clip)),
            Work::Frame(shot) => {
                if let Some(film) = &mut film {
                    film.add(&shot);
                }
            }
            Work::Sound(samples) => {
                if let Some(film) = &mut film {
                    film.hear(&samples);
                }
            }
            Work::End => {
                if let Some(film) = film.take() {
                    let _ = say.send(film.end());
                }
            }
        }
        if frame {
            *waiting.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
            waiting.1.notify_all();
        }
    }
    if let Some(film) = film.take() {
        let _ = say.send(film.end());
    }
    for thread in saving {
        let _ = thread.join();
    }
}

/// Lets go of what is older than `seconds`, or too much.
fn trim(last: &mut VecDeque<Arc<Kept>>, seconds: f64) {
    let mut bytes: usize = last.iter().map(|k| k.png.len()).sum();
    while let (Some(first), Some(newest)) = (last.front(), last.back())
        && (newest.time - first.time > seconds || bytes > LAST_BYTES || seconds <= 0.0)
    {
        bytes -= first.png.len();
        last.pop_front();
    }
}

fn said(path: PathBuf, how: Result<String, String>) -> Said {
    match how {
        Ok(about) => (ClipSaved { path, error: None }, about),
        Err(why) => (ClipSaved { path, error: Some(why) }, String::new()),
    }
}

fn save_last(path: &Path, frames: &[Arc<Kept>]) -> Result<String, String> {
    if ending(path) != "gif" {
        return Err("the last seconds are saved as a GIF: give it a name that ends in .gif".into());
    }
    let Some(newest) = frames.last() else {
        return Err("no frames were kept yet: `ctx.clips.keep_last` has them kept".into());
    };
    // Since the window has the size it has now.
    let other = frames.iter().rposition(|f| f.size != newest.size);
    save_gif(path, &frames[other.map_or(0, |i| i + 1)..], 1.0 / super::LAST_FPS)
}

/// Writes `frames`, the last one shown for `step` seconds.
fn save_gif(path: &Path, frames: &[Arc<Kept>], step: f64) -> Result<String, String> {
    let part = part_of(path, "gif");
    make_folder(path)?;
    let file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let written = gif::write(std::io::BufWriter::new(file), frames, step);
    put_in_place(&part, path, written)?;
    let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
        return Err("there was no frame".into());
    };
    Ok(about(path, first.size, last.time - first.time + step))
}

fn about(path: &Path, [width, height]: [u32; 2], seconds: f64) -> String {
    let bytes = std::fs::metadata(path).map_or(0, |m| m.len());
    let size = match bytes >> 20 {
        0 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1048576.0),
    };
    format!("{width}x{height}, {seconds:.1} s, {size}")
}

fn make_folder(path: &Path) -> Result<(), String> {
    match path.parent().filter(|d| !d.as_os_str().is_empty()) {
        Some(dir) => std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display())),
        None => Ok(()),
    }
}

/// What `path` is called until it is whole.
fn part_of(path: &Path, ending: &str) -> PathBuf {
    path.with_extension(format!("part.{ending}"))
}

fn put_in_place(part: &Path, path: &Path, written: Result<(), String>) -> Result<(), String> {
    let placed = written.and_then(|()| std::fs::rename(part, path).map_err(|e| e.to_string()));
    if placed.is_err() {
        // What there is of it is of no use.
        let _ = std::fs::remove_file(part);
    }
    placed
}

/// The first name in `clips/` that is free, for what the key saves.
pub(super) fn free_name(game: &str) -> PathBuf {
    let mut name: String = game
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while name.contains("--") {
        name = name.replace("--", "-");
    }
    let name = Some(name.trim_matches('-')).filter(|n| !n.is_empty()).unwrap_or("clip");
    let free = |n: &u32| PathBuf::from(format!("clips/{name}-{n}.gif"));
    let n = (1..).find(|n| !free(n).exists() && !part_of(&free(n), "gif").exists());
    free(&n.unwrap_or(1))
}

/// A recording that is written, on the thread.
struct Recording {
    clip: Clip,
    size: [u32; 2],
    frames: u64,
    to: To,
    sound: Option<Wav>,
    /// What was heard before the first frame was there.
    early: Vec<[f32; 2]>,
    /// What went wrong: nothing more is written.
    error: Option<String>,
}

enum To {
    /// Begins with the first frame, which says how big it is.
    Nothing,
    Gif(Vec<Arc<Kept>>),
    /// PNG files; `true`: because there is no `ffmpeg`.
    Folder(PathBuf, bool),
    Video(Child),
}

impl Recording {
    fn new(clip: Clip) -> Self {
        Self {
            clip,
            size: [0; 2],
            frames: 0,
            to: To::Nothing,
            sound: None,
            early: Vec::new(),
            error: None,
        }
    }

    fn add(&mut self, shot: &Screenshot) {
        if self.error.is_none()
            && let Err(why) = self.write(shot)
        {
            self.error = Some(why);
        }
    }

    fn write(&mut self, shot: &Screenshot) -> Result<(), String> {
        if matches!(self.to, To::Nothing) {
            self.size = [shot.width, shot.height];
            self.to = self.begin()?;
        }
        let time = self.frames as f64 / f64::from(self.clip.rate());
        self.frames += 1;
        match &mut self.to {
            To::Nothing => {}
            To::Gif(frames) => frames.push(Arc::new(Kept::new(shot, time)?)),
            To::Folder(folder, _) => {
                let path = folder.join(format!("{:05}.png", self.frames));
                let file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                write_png(std::io::BufWriter::new(file), shot, png::Compression::Fast)?;
            }
            To::Video(ffmpeg) => {
                let written = ffmpeg.stdin.as_mut().map(|pipe| pipe.write_all(&shot.rgba));
                if written.is_none_or(|w| w.is_err()) {
                    return Err(complaint(ffmpeg));
                }
            }
        }
        Ok(())
    }

    fn begin(&self) -> Result<To, String> {
        let path = &self.clip.path;
        make_folder(path)?;
        match ending(path).as_str() {
            "gif" => Ok(To::Gif(Vec::new())),
            "" => empty_folder(path.clone()).map(|folder| To::Folder(folder, false)),
            video @ ("mp4" | "mov" | "mkv" | "webm") => {
                let [width, height] = self.size;
                let mut ffmpeg = Command::new("ffmpeg");
                ffmpeg
                    .args(["-hide_banner", "-loglevel", "error", "-y"])
                    .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{width}x{height}")])
                    .args(["-r", &self.clip.rate().to_string(), "-i", "-"])
                    .args(encoding(video))
                    .arg(part_of(path, video))
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped());
                match ffmpeg.spawn() {
                    Ok(child) => Ok(To::Video(child)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        empty_folder(path.with_extension("")).map(|folder| To::Folder(folder, true))
                    }
                    Err(e) => Err(format!("can't start ffmpeg: {e}")),
                }
            }
            other => Err(format!(
                "a clip is a .gif, .mp4, .webm, .mov or .mkv, or a folder without an ending, not .{other}"
            )),
        }
    }

    fn hear(&mut self, samples: &[[f32; 2]]) {
        if matches!(self.to, To::Nothing) {
            self.early.extend(samples);
            return;
        }
        let path = match (&self.to, &self.error) {
            (To::Folder(folder, _), None) => folder.join("sound.wav"),
            (To::Video(_), None) => part_of(&self.clip.path, "wav"),
            _ => return,
        };
        let written = match &mut self.sound {
            Some(sound) => sound.add(samples),
            none => Wav::create(path).and_then(|wav| {
                let wav = none.insert(wav);
                wav.add(&std::mem::take(&mut self.early))?;
                wav.add(samples)
            }),
        };
        if let Err(e) = written {
            self.error = Some(format!("its sound: {e}"));
        }
    }

    fn end(mut self) -> Said {
        let path = match &self.to {
            To::Folder(folder, _) => folder.clone(),
            _ => self.clip.path.clone(),
        };
        let how = self.finish();
        said(path, how)
    }

    fn finish(&mut self) -> Result<String, String> {
        let path = self.clip.path.clone();
        let fps = self.clip.rate();
        let seconds = self.frames as f64 / f64::from(fps);
        let sound = self
            .sound
            .take()
            .map(Wav::finish)
            .transpose()
            .map_err(|e| e.to_string())?;
        let error = self.error.take();
        match std::mem::replace(&mut self.to, To::Nothing) {
            To::Nothing => Err(error.unwrap_or_else(|| "it ended before the first frame".into())),
            To::Gif(frames) => match error {
                Some(why) => Err(why),
                None => save_gif(&path, &frames, 1.0 / f64::from(fps)),
            },
            To::Folder(folder, wanted_video) => {
                if let Some(why) = error {
                    return Err(why);
                }
                let mut about = format!("{} pictures, {seconds:.1} s", self.frames);
                if wanted_video {
                    let name = folder.display();
                    let sound = sound.map_or(String::new(), |s| format!(" -i {}", s.display()));
                    about += &format!(
                        "; for a video, install ffmpeg and run: ffmpeg -framerate {fps} -i {name}/%05d.png{sound} -pix_fmt yuv420p {}",
                        path.display()
                    );
                }
                Ok(about)
            }
            To::Video(mut ffmpeg) => {
                drop(ffmpeg.stdin.take());
                let part = part_of(&path, &ending(&path));
                let done = match error {
                    Some(why) => {
                        let _ = ffmpeg.kill();
                        let _ = ffmpeg.wait();
                        Err(why)
                    }
                    None => finished(ffmpeg),
                };
                let done = match (&sound, done) {
                    (Some(sound), Ok(())) => with_sound(&part, sound),
                    (_, done) => done,
                };
                if let Some(sound) = sound {
                    let _ = std::fs::remove_file(sound);
                }
                put_in_place(&part, &path, done)?;
                Ok(about(&path, self.size, seconds))
            }
        }
    }
}

/// How `ffmpeg` packs a video of this kind.
fn encoding(video: &str) -> Vec<&'static str> {
    // An even size, which the encoders want, and the colors of HD video,
    // said out loud: players guess otherwise.
    let mut args = vec![
        "-vf",
        "pad=ceil(iw/2)*2:ceil(ih/2)*2,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
    ];
    args.extend(match video {
        "webm" => ["-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0"],
        _ => ["-c:v", "libx264", "-crf", "17", "-preset", "medium"],
    });
    if matches!(video, "mp4" | "mov") {
        args.extend(["-movflags", "+faststart"]);
    }
    args
}

/// Puts the sound into the video `part`.
fn with_sound(part: &Path, sound: &Path) -> Result<(), String> {
    let video = ending(part);
    let whole = part.with_extension(format!("whole.{video}"));
    let codec = if video == "webm" { "libopus" } else { "aac" };
    let child = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(part)
        .arg("-i")
        .arg(sound)
        .args(["-c:v", "copy", "-c:a", codec, "-b:a", "192k"])
        .arg(&whole)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't start ffmpeg: {e}"))?;
    put_in_place(&whole, part, finished(child))
}

fn finished(child: Child) -> Result<(), String> {
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    match output.status.success() {
        true => Ok(()),
        false => Err(format!("ffmpeg: {}", String::from_utf8_lossy(&output.stderr).trim())),
    }
}

/// Why `ffmpeg` stopped listening.
fn complaint(ffmpeg: &mut Child) -> String {
    use std::io::Read as _;
    let mut text = String::new();
    if let Some(errors) = &mut ffmpeg.stderr {
        let _ = errors.read_to_string(&mut text);
    }
    format!("ffmpeg: {}", text.trim())
}

/// `path` as a folder for the frames, with nothing else in it.
fn empty_folder(path: PathBuf) -> Result<PathBuf, String> {
    if std::fs::read_dir(&path).is_ok_and(|mut files| files.next().is_some()) {
        return Err(format!("there is something in {} already", path.display()));
    }
    std::fs::create_dir_all(&path).map_err(|e| format!("could not create {}: {e}", path.display()))?;
    Ok(path)
}

/// A sound file that grows.
struct Wav {
    path: PathBuf,
    file: std::io::BufWriter<std::fs::File>,
    samples: u32,
}

impl Wav {
    fn create(path: PathBuf) -> std::io::Result<Self> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        file.write_all(&Self::head(0))?;
        Ok(Self { path, file, samples: 0 })
    }

    /// The start of a file with `samples` samples: 16 bit, two channels.
    fn head(samples: u32) -> [u8; 44] {
        let bytes = samples.saturating_mul(4);
        let mut head = [0; 44];
        let parts: [(usize, &[u8]); 10] = [
            (0, b"RIFF"),
            (4, &bytes.saturating_add(36).to_le_bytes()),
            (8, b"WAVEfmt "),
            (16, &16u32.to_le_bytes()),
            (20, &[1, 0, 2, 0]),
            (24, &SAMPLE_RATE.to_le_bytes()),
            (28, &(SAMPLE_RATE * 4).to_le_bytes()),
            (32, &[4, 0, 16, 0]),
            (36, b"data"),
            (40, &bytes.to_le_bytes()),
        ];
        for (at, part) in parts {
            head[at..at + part.len()].copy_from_slice(part);
        }
        head
    }

    fn add(&mut self, samples: &[[f32; 2]]) -> std::io::Result<()> {
        for sample in samples.iter().flatten() {
            let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            self.file.write_all(&value.to_le_bytes())?;
        }
        self.samples = self.samples.saturating_add(samples.len() as u32);
        Ok(())
    }

    fn finish(mut self) -> std::io::Result<PathBuf> {
        use std::io::Seek as _;
        self.file.seek(std::io::SeekFrom::Start(0))?;
        self.file.write_all(&Self::head(self.samples))?;
        self.file.flush()?;
        Ok(self.path)
    }
}
