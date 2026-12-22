//! The requests of 工具 › 翻译 (`wisp_core::inplace`): a file's paragraphs sent several at a time, a few requests at
//! once, on threads of their own. The window and the example `inplace_probe` both run it, off any thread that draws.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use wisp_core::ai::{self, Profile};
use wisp_core::glossary;
use wisp_core::inplace::{self, Document, Kind, Unit};

use crate::pages::{self, Drawn};

/// What a file is to be translated with. Its paragraphs are copied, so that nothing holds the file while it runs.
#[derive(Clone)]
pub struct Job {
    pub kind: Kind,
    pub units: Vec<Unit>,
    pub wanted: Vec<usize>,
    pub from: &'static str,
    pub to: String,
    pub profile: Profile,
    /// What the person asks of every translation (设置 › 任务).
    pub usual: String,
    pub workers: usize,
    /// The terms it keeps to (Chinese, other), settled for all the files translated together (`Terms`).
    pub terms: Vec<(String, String)>,
    /// The service did not answer when it was asked for them: it is asked once more, not another round.
    pub refused: bool,
}

/// Files whose terms are settled together, before the first is translated: a word is then said one way in all of them.
pub struct Terms {
    /// The language beside Chinese.
    pub other: String,
    pub texts: Vec<String>,
    pub profile: Profile,
    pub usual: String,
}

impl Terms {
    pub fn new(files: &[&Document], other: &str, to: impl Fn(&Document) -> String, profile: Profile, usual: &str) -> Terms {
        let wanted: Vec<Vec<usize>> = files.iter().map(|file| file.wanted(&to(file))).collect();
        let files: Vec<(&[Unit], &[usize], &str)> = files.iter().zip(&wanted).map(|(file, wanted)| (file.units.as_slice(), wanted.as_slice(), file.language())).collect();
        Terms { other: other.into(), texts: inplace::terms_texts(&files), profile, usual: usual.into() }
    }

    /// Ask for them, one text after the other, each being told what is settled: `table` is what files translated
    /// before have, and comes back with more. Whether every text was answered.
    pub fn settle(&self, table: &mut Vec<(String, String)>, stop: &AtomicBool) -> bool {
        for text in &self.texts {
            if stop.load(Ordering::Relaxed) { return false }
            let (system, message) = inplace::terms_prompt(text, &self.other, table, &self.usual);
            let said = ai::plain_request(&self.profile, &system, &message).and_then(|request| crate::complete(request, self.profile.protocol));
            let Ok(said) = said else { return false };
            inplace::settle(table, glossary::parse_proposals(&said));
        }
        true
    }
}

/// How far a run is: paragraphs done of all, or the terms still being settled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress { pub done: usize, pub total: usize, pub terms: bool }

/// What a run came to: each paragraph's translation by its text. `error` is why some have none.
#[derive(Clone, Debug, Default)]
pub struct Outcome { pub said: HashMap<String, String>, pub error: Option<String> }

/// So many requests failing with none answered: the rest would fail too.
const GIVE_UP: usize = 3;

impl Job {
    pub fn new(file: &Document, to: &str, profile: Profile, usual: &str, workers: usize) -> Job {
        Job { kind: file.kind, units: file.units.clone(), wanted: file.wanted(to), from: file.language(), to: to.into(), profile, usual: usual.into(), workers, terms: vec![], refused: false }
    }

    /// Translate what `known` does not have yet. `tell` hears of every step; `stop` ends it once what is under way is back.
    pub fn run(&self, known: HashMap<String, String>, stop: &AtomicBool, tell: &(dyn Fn(Progress) + Sync)) -> Outcome {
        let total = self.wanted.len();
        let left: Vec<usize> = self.wanted.iter().copied().filter(|at| !known.contains_key(&self.units[*at].text)).collect();
        let chunks = inplace::chunks(&self.units, &left);
        let count = |said: &HashMap<String, String>| self.wanted.iter().filter(|at| said.contains_key(&self.units[**at].text)).count();
        let terms = inplace::directed(&self.terms, self.from, &self.to);
        tell(Progress { done: count(&known), total, terms: false });
        let said = Mutex::new(known);
        let error = Mutex::new(None);
        let (next, failed, answered) = (AtomicUsize::new(0), AtomicUsize::new(if self.refused { GIVE_UP - 1 } else { 0 }), AtomicUsize::new(0));
        std::thread::scope(|scope| {
            for _ in 0..self.workers.clamp(1, 16).min(chunks.len()) {
                scope.spawn(|| loop {
                    let gave_up = answered.load(Ordering::Relaxed) == 0 && failed.load(Ordering::Relaxed) >= GIVE_UP;
                    if stop.load(Ordering::Relaxed) || gave_up { return }
                    let Some(chunk) = chunks.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                    let (found, wrong) = self.chunk(chunk, &terms, stop);
                    if found.is_empty() { failed.fetch_add(1, Ordering::Relaxed); } else { answered.fetch_add(1, Ordering::Relaxed); }
                    if let Some(wrong) = wrong { error.lock().unwrap().get_or_insert(wrong); }
                    let mut said = said.lock().unwrap();
                    said.extend(found);
                    tell(Progress { done: count(&said), total, terms: false });
                });
            }
        });
        Outcome { said: said.into_inner().unwrap(), error: error.into_inner().unwrap() }
    }

    fn ask(&self, chunk: &[usize], terms: &[(String, String)]) -> Result<Vec<Option<String>>, String> {
        let message = inplace::message(&self.units, chunk);
        let system = inplace::instructions(self.kind, &self.to, &message, &glossary::occurring(&message, terms), &self.usual);
        let said = crate::complete(ai::plain_request(&self.profile, &system, &message)?, self.profile.protocol)?;
        Ok(inplace::read_answer(&self.units, chunk, &said))
    }

    /// A chunk asked for; what is missing of the answer, or came back without its signs, is asked for once more, each
    /// by itself.
    fn chunk(&self, chunk: &[usize], terms: &[(String, String)], stop: &AtomicBool) -> (Vec<(String, String)>, Option<String>) {
        let (mut out, mut wrong) = (vec![], None);
        let answers = self.ask(chunk, terms).unwrap_or_else(|error| { wrong = Some(error); vec![None; chunk.len()] });
        // Not answered at all: asking for each by itself would only fail as often.
        if wrong.is_some() && chunk.len() == 1 { return (out, wrong) }
        let cut = wrong.is_none();
        for (at, said) in chunk.iter().zip(answers) {
            let unit = &self.units[*at];
            let good = said.as_ref().is_some_and(|said| inplace::whole(unit, said));
            let again = if good || !cut || stop.load(Ordering::Relaxed) { None } else {
                match self.ask(&[*at], terms) { Ok(mut said) => said.pop().flatten(), Err(error) => { wrong = Some(error); None } }
            };
            // With its signs still lost it is taken all the same: they are put at its end (`tags`).
            if let Some(said) = again.filter(|again| said.is_none() || inplace::whole(unit, again)).or(said) { out.push((unit.text.clone(), said)) }
        }
        if wrong.is_none() && out.len() < chunk.len() { wrong = Some("模型没有译出其中几段。".into()) }
        (out, wrong)
    }
}

/// How large a page is drawn to read its colours: half a pixel to a point.
const LOOK: f32 = 0.5;

/// The colours of a PDF's pages, for the words that can only be covered (`inplace::Ground`). A page is drawn when it
/// is first asked for.
pub struct Grounds { data: Vec<u8>, drawn: Mutex<HashMap<usize, Option<Drawn>>> }

impl Grounds {
    pub fn new(data: Vec<u8>) -> Grounds { Grounds { data, drawn: Mutex::new(HashMap::new()) } }

    /// The colour most of a box has: that of the paper, since words take less of it.
    pub fn at(&self, page: usize, [x0, y0, x1, y1]: [f32; 4]) -> Option<[u8; 3]> {
        let mut drawn = self.drawn.lock().unwrap();
        let page = drawn.entry(page).or_insert_with(|| {
            let mut found = None;
            pages::draw(self.data.clone(), |at| at == page, 1, |_, _| LOOK, &mut |_, page| { found = Some(page); Ok(()) }).ok()?;
            found
        }).as_ref()?;
        let (width, height) = (page.width as usize, page.height as usize);
        let span = |from: f32, to: f32, most: usize| ((from * LOOK).max(0.) as usize).min(most)..((to * LOOK).ceil().max(0.) as usize).min(most);
        let mut counts: HashMap<[u8; 3], (usize, [u32; 3])> = HashMap::new();
        for y in span(y0, y1, height) {
            for x in span(x0, x1, width) {
                let pixel: [u8; 3] = page.rgba.get((y * width + x) * 4..(y * width + x) * 4 + 3)?.try_into().ok()?;
                // Near colours are one: the grain of a scan.
                let (count, sum) = counts.entry(pixel.map(|c| c / 16)).or_default();
                *count += 1;
                for (sum, c) in sum.iter_mut().zip(pixel) { *sum += u32::from(c) }
            }
        }
        let (count, sum) = counts.into_values().max_by_key(|(count, _)| *count)?;
        Some(sum.map(|sum| (sum / count as u32) as u8))
    }
}
