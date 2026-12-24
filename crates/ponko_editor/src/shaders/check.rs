//! Finds the errors of a shader while it is being written. A shader is
//! compiled many times for that, so it is done beside the window's thread,
//! a moment after the last key.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;
use ponko::gfx::Graphics;
use ponko::render::{ShaderKind, ShownValue};

/// So long after the last key it is looked at, in seconds.
const PAUSE: f64 = 0.25;

/// Something that is wrong with the code, and where: line and column from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flaw {
    pub line: u32,
    pub column: u32,
    pub text: String,
    /// What the compiler says beyond the first line.
    pub more: String,
}

/// What is asked: the code, and the byte of a value to show as a color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub source: String,
    pub show: Option<usize>,
}

pub struct Answer {
    pub to: Question,
    pub kind: Option<ShaderKind>,
    pub flaws: Vec<Flaw>,
    pub shown: Option<Result<ShownValue, String>>,
}

#[derive(Default)]
pub struct Checker {
    running: Option<Receiver<Answer>>,
    /// The last one it was asked, and since when it is.
    asked: Option<(Question, f64)>,
    pub last: Option<Answer>,
}

impl Checker {
    /// Whether `last` isn't about the code as it is.
    pub fn is_behind(&self) -> bool {
        self.asked.as_ref().map(|(q, _)| q) != self.last.as_ref().map(|a| &a.to)
    }

    /// Goes on with it; whether there is a new answer.
    pub fn go_on(&mut self, ctx: &egui::Context, name: &str, now: Question) -> bool {
        let time = ctx.input(|i| i.time);
        let at_once = self.last.is_none();
        if self.asked.as_ref().is_none_or(|(before, _)| *before != now) {
            self.asked = Some((now, time));
        }
        let mut news = false;
        if let Some(running) = &self.running {
            match running.try_recv() {
                Ok(answer) => {
                    self.last = Some(answer);
                    self.running = None;
                    news = true;
                }
                Err(TryRecvError::Empty) => return false,
                // The thread ended without one.
                Err(TryRecvError::Disconnected) => {
                    self.running = None;
                    let to = self.asked.as_ref().map(|(q, _)| q.clone());
                    self.last = to.map(|to| Answer {
                        kind: super::kind_of(&to.source),
                        to,
                        flaws: vec![Flaw {
                            line: 1,
                            column: 1,
                            text: "the compiler can't go through this".into(),
                            more: String::new(),
                        }],
                        shown: None,
                    });
                    news = true;
                }
            }
        }
        let Some((question, since)) = self.asked.as_ref().filter(|_| self.is_behind()) else {
            return news;
        };
        let left = since + PAUSE - time;
        if left > 0.0 && !at_once {
            ctx.request_repaint_after_secs(left as f32);
            return news;
        }
        let (send, there) = channel();
        let (question, name, ctx) = (question.clone(), name.to_string(), ctx.clone());
        let work = move || {
            let _ = send.send(answer(&name, question));
            ctx.request_repaint();
        };
        if std::thread::Builder::new()
            .name("shader check".into())
            .spawn(work)
            .is_ok()
        {
            self.running = Some(there);
        }
        news
    }
}

fn answer(name: &str, to: Question) -> Answer {
    let kind = super::kind_of(&to.source);
    let Some(known) = kind else {
        let text = if to.source.contains('@') {
            "this has entry points of its own: Ponko's shaders are only a function, and the engine calls it"
        } else {
            "nothing here is drawn yet: it needs a function `surface` for models, `fragment` for sprites or `effect` for the whole picture"
        };
        let flaw = Flaw {
            line: 1,
            column: 1,
            text: text.into(),
            more: String::new(),
        };
        return Answer {
            to,
            kind,
            flaws: vec![flaw],
            shown: None,
        };
    };
    let last = to.source.lines().count().max(1) as u32;
    let flaws: Vec<Flaw> = Graphics::shader_errors(known, name, &to.source)
        .into_iter()
        .map(|e| {
            let inside = !e.in_engine_code;
            let notes = e.notes.iter().map(String::as_str);
            let more: Vec<&str> = Some(e.label.as_str())
                .into_iter()
                .chain(notes)
                .filter(|n| !n.is_empty())
                .collect();
            Flaw {
                line: e.line.filter(|_| inside).unwrap_or(last).clamp(1, last),
                column: e.column.filter(|_| inside).unwrap_or(1),
                text: super::words::no_such_name(&to.source, &e.message, known).unwrap_or(e.message),
                more: more.join("\n"),
            }
        })
        .collect();
    let shown = to
        .show
        .filter(|_| flaws.is_empty())
        .map(|at| Graphics::show_in_shader(known, &to.source, at));
    Answer { to, kind, flaws, shown }
}
