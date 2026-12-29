//! Speech text prepared before it is needed (ADR 0022, 0023). A round's spoken texts depend only on its questions: the
//! spoken form of each question, the sentence stating its correct answer and that sentence's spoken form. They are
//! made in the background as soon as the round is picked, question by question in the round's order, one LLM call at
//! a time, and kept in the text cache. When the LLM is shared with verdicts, never while a verdict is waiting; a
//! worker of its own (ADR 0030) needn't wait. /api/tts then only reads the cache and never waits for the LLM, and a
//! game starts once its first questions are prepared (`Preparer::ready`). A question is also queued when it is saved,
//! and every question in a backfill (`Preparer::backfill`) behind everything else (ADR 0038), so a round mostly finds
//! its texts in the cache already.

use std::{
    collections::{HashSet, VecDeque},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};

use tokio::sync::{watch, Notify};

use crate::{
    explain_mistake, explanation,
    services::{Judge, TextCache},
    speakable, Grade, Question,
};

/// Most texts waiting to be prepared; more are dropped (and spoken as written), so arbitrary /api/tts input can't
/// grow the queue forever. A few full rounds; a new round drops the oldest ones' texts.
const MAX_PENDING: usize = 1000;
/// The LLM calls one question takes at most (`Preparer::prepare`): its spoken form, the sentence with its correct answer
/// and that sentence's two spoken forms.
const QUESTION_STEPS: usize = 4;

/// Something to prepare.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Prep {
    /// The spoken form of a text.
    Speech(String),
    /// Everything said about the question: its spoken form, then what is said after a wrong answer (the sentence with
    /// its correct answer, as text and spoken).
    Question(Question),
}

/// What waits to be prepared.
#[derive(Default)]
struct Queue {
    /// Waiting in order.
    waiting: VecDeque<Prep>,
    /// Everything waiting or being prepared, so nothing is queued twice.
    known: HashSet<Prep>,
    /// A backfill's questions, taken only when nothing is `waiting`.
    backlog: VecDeque<Prep>,
    /// The text being prepared came from `backlog`.
    backlog_busy: bool,
}

impl Queue {
    /// The backfill's questions not finished yet.
    fn backlog_left(&self) -> usize {
        self.backlog.len() + usize::from(self.backlog_busy)
    }
}

/// The queue of texts to prepare and the verdicts in flight; `run` works through the queue.
pub struct Preparer {
    queue: Mutex<Queue>,
    added: Notify,
    /// How many of its steps the text being prepared has behind it.
    steps_done: AtomicUsize,
    /// How many verdicts wait for the LLM. The workers take jobs in order, so preparing waits while any does.
    verdicts: watch::Sender<usize>,
    /// Whether preparing shares the LLM with verdicts and so waits for them (`verdicts`).
    yields_to_verdicts: bool,
    /// `Queue::backlog_left`, for `backfill` to wait on.
    backlog_left: watch::Sender<usize>,
    /// How many of the backfill's questions the LLM could not prepare.
    backlog_failed: AtomicUsize,
}

/// Held while a verdict waits for the LLM (`Preparer::verdict`).
pub struct VerdictInFlight<'a>(&'a watch::Sender<usize>);

impl Drop for VerdictInFlight<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

impl Default for Preparer {
    /// One that shares the LLM with verdicts.
    fn default() -> Self {
        Self::new(true)
    }
}

impl Preparer {
    /// `yields_to_verdicts`: the LLM that prepares also judges, so nothing is sent to it while a verdict waits.
    pub fn new(yields_to_verdicts: bool) -> Self {
        Self {
            queue: Mutex::default(),
            added: Notify::new(),
            steps_done: AtomicUsize::new(0),
            verdicts: watch::Sender::new(0),
            yields_to_verdicts,
            backlog_left: watch::Sender::new(0),
            backlog_failed: AtomicUsize::new(0),
        }
    }

    /// Queues a round's questions in their order, ahead of everything waiting: the newest round is the one a player
    /// is about to start, and earlier ones may have been abandoned (a reload, back to the start screen). When the queue
    /// is full, the texts queued last of the oldest rounds are dropped.
    pub fn round(&self, questions: &[Question]) {
        let mut queue = self.lock();
        let Queue { waiting, known, .. } = &mut *queue;
        let round: Vec<Prep> = questions.iter().cloned().map(Prep::Question).collect();
        let (moved, rest): (VecDeque<Prep>, VecDeque<Prep>) =
            waiting.drain(..).partition(|prep| round.contains(prep));
        *waiting = rest;
        for prep in round.into_iter().rev() {
            // known but no longer waiting: being prepared now, so not queued again
            if moved.contains(&prep) || known.insert(prep.clone()) {
                waiting.push_front(prep);
            }
        }
        while known.len() > MAX_PENDING {
            let Some(dropped) = waiting.pop_back() else { break };
            known.remove(&dropped);
        }
        drop(queue);
        self.added.notify_one();
    }

    /// How many of the questions `ids`, from the first, have nothing left to prepare: their texts are in the cache,
    /// or the LLM could not make them and they are spoken as written.
    pub fn ready(&self, ids: &[String]) -> usize {
        let queue = self.lock();
        let pending = |id: &String| queue.known.iter().any(|prep| matches!(prep, Prep::Question(q) if &q.id == id));
        ids.iter().take_while(|id| !pending(id)).count()
    }

    /// How far the questions `ids` are prepared, in percent, counting the finished steps of the one being prepared.
    pub fn percent(&self, ids: &[String]) -> usize {
        let queue = self.lock();
        let is = |prep: &Prep, id: &String| matches!(prep, Prep::Question(q) if &q.id == id);
        let steps = |id: &String| {
            if !queue.known.iter().any(|prep| is(prep, id)) {
                QUESTION_STEPS
            } else if queue.waiting.iter().any(|prep| is(prep, id)) {
                0
            } else {
                self.steps_done.load(Ordering::Relaxed)
            }
        };
        match ids.len() * QUESTION_STEPS {
            0 => 100,
            total => ids.iter().map(steps).sum::<usize>() * 100 / total,
        }
    }

    /// Queues what isn't already waiting or being prepared, behind what is waiting but ahead of a backfill.
    pub fn add(&self, preps: impl IntoIterator<Item = Prep>) {
        let mut queue = self.lock();
        let Queue { waiting, known, .. } = &mut *queue;
        for prep in preps {
            if known.len() >= MAX_PENDING {
                tracing::warn!("too many texts to prepare, the rest are spoken as written");
                break;
            }
            if known.insert(prep.clone()) {
                waiting.push_back(prep);
            }
        }
        drop(queue);
        self.added.notify_one();
    }

    /// Queues `questions` behind everything else, in place of an earlier backfill's that are still waiting, and
    /// resolves once all of them are prepared: `true` when the LLM could prepare every one. One whose texts are in the
    /// cache only costs cache reads.
    pub async fn backfill(&self, questions: Vec<Question>) -> bool {
        let mut left = self.backlog_left.subscribe();
        {
            let mut queue = self.lock();
            queue.backlog = questions.into_iter().map(Prep::Question).collect();
            self.backlog_failed.store(0, Ordering::Relaxed);
            self.backlog_left.send_replace(queue.backlog_left());
        }
        self.added.notify_one();
        // the sender lives in `self`
        let _ = left.wait_for(|n| *n == 0).await;
        self.backlog_failed.load(Ordering::Relaxed) == 0
    }

    /// The next text to prepare: what is waiting, else the backfill's next question not already known.
    fn next(&self) -> Option<Prep> {
        let mut queue = self.lock();
        self.steps_done.store(0, Ordering::Relaxed);
        if let Some(prep) = queue.waiting.pop_front() {
            return Some(prep);
        }
        while let Some(prep) = queue.backlog.pop_front() {
            if queue.known.insert(prep.clone()) {
                queue.backlog_busy = true;
                return Some(prep);
            }
        }
        self.backlog_left.send_replace(queue.backlog_left());
        None
    }

    /// `prep` is done: it can be queued again, and counts as finished for the backfill it came from.
    fn finished(&self, prep: &Prep, failed: bool) {
        let mut queue = self.lock();
        queue.known.remove(prep);
        if std::mem::take(&mut queue.backlog_busy) {
            if failed {
                self.backlog_failed.fetch_add(1, Ordering::Relaxed);
            }
            self.backlog_left.send_replace(queue.backlog_left());
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        // each change is a push, a pop or a remove, so the queue stays consistent even if a holder panicked
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Marks a verdict as waiting for the LLM until the returned value is dropped.
    pub fn verdict(&self) -> VerdictInFlight<'_> {
        self.verdicts.send_modify(|n| *n += 1);
        VerdictInFlight(&self.verdicts)
    }

    /// Prepares the queued texts one at a time, forever. A text the LLM can't prepare is only logged: it is spoken as
    /// written, and queued again the next time it is asked for.
    pub async fn run(&self, judge: &dyn Judge, cache: &dyn TextCache) {
        let mut verdicts = self.verdicts.subscribe();
        loop {
            let Some(prep) = self.next() else {
                self.added.notified().await;
                continue;
            };
            let wait_for = self.yields_to_verdicts.then_some(&mut verdicts);
            let prepared = self.prepare(&prep, judge, cache, wait_for).await;
            if let Err(e) = &prepared {
                tracing::warn!("cannot prepare {prep:?}: {e:#}");
            }
            self.finished(&prep, prepared.is_err());
        }
    }

    fn step_done(&self) {
        self.steps_done.fetch_add(1, Ordering::Relaxed);
    }

    async fn prepare(
        &self,
        prep: &Prep,
        judge: &dyn Judge,
        cache: &dyn TextCache,
        mut verdicts: Option<&mut watch::Receiver<usize>>,
    ) -> anyhow::Result<()> {
        match prep {
            Prep::Speech(text) => {
                no_verdicts(verdicts.as_deref_mut()).await;
                speakable(judge, cache, text).await?;
            }
            Prep::Question(q) => {
                no_verdicts(verdicts.as_deref_mut()).await;
                speakable(judge, cache, &q.question).await?;
                self.step_done();
                no_verdicts(verdicts.as_deref_mut()).await;
                let fact = explain_mistake(judge, cache, q).await?;
                self.step_done();
                // the frontend says the explanation, or the expected answer when there is none
                let spoken = if fact.is_empty() {
                    vec![q.answer.clone()]
                } else {
                    vec![explanation(&fact, Grade::Wrong), explanation(&fact, Grade::TooGeneral)]
                };
                for text in spoken {
                    no_verdicts(verdicts.as_deref_mut()).await;
                    speakable(judge, cache, &text).await?;
                    self.step_done();
                }
            }
        }
        Ok(())
    }
}

/// Waits until no verdict waits for the LLM: one sent then has only the call that follows ahead of it. `None`: the
/// LLM doesn't judge, so there is nothing to wait for.
async fn no_verdicts(verdicts: Option<&mut watch::Receiver<usize>>) {
    if let Some(verdicts) = verdicts {
        // the sender lives in the `Preparer`, which outlives `run`
        let _ = verdicts.wait_for(|n| *n == 0).await;
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use super::*;
    use crate::{cache::MemoryCache, services::{BoxFuture, Purpose}, speakable_if_ready};

    /// Answers the fact prompt with a sentence and every other prompt with a spoken form, and records the prompts.
    #[derive(Default)]
    struct ScriptedJudge(Mutex<Vec<String>>);

    impl Judge for ScriptedJudge {
        fn complete(&self, _: Purpose, prompt: String, _: serde_json::Value, _: u32)
            -> BoxFuture<'_, anyhow::Result<String>> {
            let reply = if prompt.contains("<input>") {
                r#"{"names": [], "text": "mówione"}"#
            } else {
                r#"{"sentence": "To jest Kanberra."}"#
            };
            self.0.lock().unwrap().push(prompt);
            Box::pin(async move { Ok(reply.to_string()) })
        }

        fn model(&self) -> &str {
            "scripted"
        }
    }

    /// Never answers.
    struct FailingJudge;

    impl Judge for FailingJudge {
        fn complete(&self, _: Purpose, _: String, _: serde_json::Value, _: u32)
            -> BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async { anyhow::bail!("no reply") })
        }

        fn model(&self) -> &str {
            "failing"
        }
    }

    fn canberra() -> Question {
        Question { id: "c".into(), question: "Stolica Australii?".into(), answer: "Canberra".into() }
    }

    /// Runs `preparer` until it has nothing left to do.
    async fn prepare_all(preparer: &Preparer, judge: &ScriptedJudge, cache: &MemoryCache) {
        let done = async {
            while !preparer.lock().known.is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            _ = preparer.run(judge, cache) => unreachable!("run never returns"),
            _ = tokio::time::timeout(Duration::from_secs(5), done) => {}
        }
    }

    #[tokio::test]
    async fn a_round_leaves_every_spoken_text_in_the_cache() {
        let (preparer, judge, cache) = (Preparer::default(), ScriptedJudge::default(), MemoryCache::default());
        preparer.round(&[canberra()]);
        prepare_all(&preparer, &judge, &cache).await;
        for text in ["Stolica Australii?", "To jest Kanberra.", "Za mało konkretnie — To jest Kanberra."] {
            assert_eq!(speakable_if_ready(&judge, &cache, text).await.as_deref(), Some("mówione"), "{text}");
        }
        // question, fact, and the two spoken forms of the fact
        assert_eq!(judge.0.lock().unwrap().len(), 4);
    }

    fn question(id: &str) -> Question {
        Question { id: id.into(), question: format!("Pytanie {id}?"), answer: id.into() }
    }

    fn waiting_ids(preparer: &Preparer) -> Vec<String> {
        let queue = preparer.lock();
        queue.waiting.iter().map(|prep| if let Prep::Question(q) = prep { q.id.clone() } else { String::new() }).collect()
    }

    #[test]
    fn a_new_round_goes_ahead_of_earlier_ones() {
        let preparer = Preparer::default();
        preparer.round(&[question("a"), question("b")]);
        preparer.round(&[question("c"), question("b")]);
        assert_eq!(waiting_ids(&preparer), ["c", "b", "a"]);
    }

    #[test]
    fn a_full_queue_drops_the_oldest_rounds_texts() {
        let preparer = Preparer::default();
        let old: Vec<Question> = (0..MAX_PENDING).map(|i| question(&format!("old{i}"))).collect();
        preparer.round(&old);
        preparer.round(&[question("new")]);
        let waiting = waiting_ids(&preparer);
        assert_eq!(waiting.len(), MAX_PENDING);
        assert_eq!(waiting.first().map(String::as_str), Some("new"));
        assert_eq!(preparer.ready(&[format!("old{}", MAX_PENDING - 1)]), 1, "dropped, so nothing left to do");
    }

    #[tokio::test]
    async fn ready_counts_the_prepared_questions_from_the_first() {
        let (preparer, judge, cache) = (Preparer::default(), ScriptedJudge::default(), MemoryCache::default());
        let ids = ["a", "b", "c"].map(String::from);
        preparer.round(&[question("b")]);
        prepare_all(&preparer, &judge, &cache).await;
        preparer.round(&[question("a"), question("b"), question("c")]);
        assert_eq!(preparer.ready(&ids), 0);
        prepare_all(&preparer, &judge, &cache).await;
        assert_eq!(preparer.ready(&ids), 3);
    }

    #[tokio::test]
    async fn percent_counts_the_steps_of_the_question_being_prepared() {
        /// Answers the first `n` prompts like `ScriptedJudge`, then never replies.
        struct StuckAfter(usize, ScriptedJudge);
        impl Judge for StuckAfter {
            fn complete(&self, purpose: Purpose, prompt: String, schema: serde_json::Value, max: u32)
                -> BoxFuture<'_, anyhow::Result<String>> {
                if self.1 .0.lock().unwrap().len() == self.0 {
                    return Box::pin(std::future::pending());
                }
                self.1.complete(purpose, prompt, schema, max)
            }

            fn model(&self) -> &str {
                "stuck"
            }
        }
        let ids = ["a", "b"].map(String::from);
        for (answered, one, both) in [(0, 0, 0), (1, 25, 12), (3, 75, 37), (4, 100, 50)] {
            let (preparer, cache) = (Preparer::default(), MemoryCache::default());
            preparer.round(&[question("a"), question("b")]);
            assert_eq!(preparer.percent(&ids), 0);
            let judge = StuckAfter(answered, ScriptedJudge::default());
            let _ = tokio::time::timeout(Duration::from_millis(50), preparer.run(&judge, &cache)).await;
            assert_eq!(preparer.percent(&ids[..1]), one, "after {answered} replies");
            assert_eq!(preparer.percent(&ids), both, "after {answered} replies");
        }
        assert_eq!(Preparer::default().percent(&ids), 100, "nothing left to prepare");
    }

    #[tokio::test]
    async fn a_question_the_llm_cannot_prepare_is_ready() {
        let (preparer, cache) = (Preparer::default(), MemoryCache::default());
        preparer.round(&[canberra()]);
        tokio::select! {
            _ = preparer.run(&FailingJudge, &cache) => unreachable!("run never returns"),
            _ = tokio::time::timeout(Duration::from_secs(5), async {
                while preparer.ready(&["c".into()]) == 0 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }) => {}
        }
        assert_eq!(preparer.ready(&["c".into()]), 1);
    }

    #[tokio::test]
    async fn a_text_queued_twice_is_prepared_once() {
        let (preparer, judge, cache) = (Preparer::default(), ScriptedJudge::default(), MemoryCache::default());
        preparer.add([Prep::Speech("Raz".into()), Prep::Speech("Raz".into())]);
        preparer.add([Prep::Speech("Raz".into())]);
        prepare_all(&preparer, &judge, &cache).await;
        assert_eq!(judge.0.lock().unwrap().len(), 1);
        // once prepared, it is read from the cache
        preparer.add([Prep::Speech("Raz".into())]);
        prepare_all(&preparer, &judge, &cache).await;
        assert_eq!(judge.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn nothing_is_prepared_while_a_verdict_waits() {
        let (preparer, judge, cache) =
            (Arc::new(Preparer::default()), Arc::new(ScriptedJudge::default()), Arc::new(MemoryCache::default()));
        let verdict = preparer.verdict();
        preparer.add([Prep::Speech("Raz".into())]);
        let worker = {
            let (preparer, judge, cache) = (preparer.clone(), judge.clone(), cache.clone());
            tokio::spawn(async move { preparer.run(judge.as_ref(), cache.as_ref()).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(judge.0.lock().unwrap().is_empty());
        drop(verdict);
        tokio::time::timeout(Duration::from_secs(5), async {
            while judge.0.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        worker.abort();
    }

    #[tokio::test]
    async fn a_preparer_with_its_own_llm_does_not_wait_for_verdicts() {
        let (preparer, judge, cache) = (Preparer::new(false), ScriptedJudge::default(), MemoryCache::default());
        let _verdict = preparer.verdict();
        preparer.add([Prep::Speech("Raz".into())]);
        prepare_all(&preparer, &judge, &cache).await;
        assert_eq!(judge.0.lock().unwrap().len(), 1);
    }

    /// Runs `preparer` until a backfill of `questions` is done; whether every one was prepared.
    async fn backfill_all(preparer: &Preparer, judge: &dyn Judge, cache: &MemoryCache, questions: Vec<Question>)
        -> bool {
        tokio::select! {
            _ = preparer.run(judge, cache) => unreachable!("run never returns"),
            done = tokio::time::timeout(Duration::from_secs(5), preparer.backfill(questions)) => done.expect("backfill"),
        }
    }

    #[tokio::test]
    async fn a_backfill_comes_after_the_queued_texts() {
        let (preparer, judge, cache) = (Preparer::default(), ScriptedJudge::default(), MemoryCache::default());
        preparer.add([Prep::Speech("Raz".into())]);
        assert!(backfill_all(&preparer, &judge, &cache, vec![question("a"), question("b")]).await);
        let prompts = judge.0.lock().unwrap();
        let asked = |text: &str| prompts.iter().position(|p| p.contains(text)).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(asked("Raz"), 0, "the queued text goes first");
        assert!(asked("Pytanie a?") < asked("Pytanie b?"));
    }

    #[tokio::test]
    async fn a_backfill_asks_the_llm_only_for_what_is_not_cached() {
        let (preparer, judge, cache) = (Preparer::default(), ScriptedJudge::default(), MemoryCache::default());
        let questions = vec![question("a"), question("b")];
        assert!(backfill_all(&preparer, &judge, &cache, questions.clone()).await);
        let asked = judge.0.lock().unwrap().len();
        assert!(backfill_all(&preparer, &judge, &cache, questions).await);
        assert_eq!(judge.0.lock().unwrap().len(), asked);
    }

    #[tokio::test]
    async fn a_backfill_reports_a_question_the_llm_cannot_prepare() {
        let (preparer, cache) = (Preparer::default(), MemoryCache::default());
        assert!(!backfill_all(&preparer, &FailingJudge, &cache, vec![question("a")]).await);
        assert!(backfill_all(&preparer, &FailingJudge, &cache, Vec::new()).await, "nothing to prepare");
    }
}
