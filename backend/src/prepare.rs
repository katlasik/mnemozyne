//! Speech text prepared before it is needed (ADR 0022). A round's spoken texts depend only on its questions: the
//! spoken form of each question, the sentence stating its correct answer and that sentence's spoken form. They are
//! made in the background as soon as the round is picked, one LLM call at a time and never while a verdict is
//! waiting, and kept in the text cache. /api/tts then only reads the cache and never waits for the LLM.

use std::{
    collections::{HashSet, VecDeque},
    sync::Mutex,
};

use tokio::sync::{watch, Notify};

use crate::{
    explain_mistake, explanation,
    services::{Judge, TextCache},
    speakable, Grade, Question,
};

/// Most texts waiting to be prepared; more are dropped (and spoken as written), so arbitrary /api/tts input can't
/// grow the queue forever. A few full rounds.
const MAX_PENDING: usize = 1000;

/// Something to prepare.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Prep {
    /// The spoken form of a text.
    Speech(String),
    /// What is said after a wrong answer to the question: the sentence with its correct answer, as text and spoken.
    Correction(Question),
}

/// The queue of texts to prepare and the verdicts in flight; `run` works through the queue.
pub struct Preparer {
    /// Waiting in order, and everything waiting or being prepared, so nothing is queued twice.
    queue: Mutex<(VecDeque<Prep>, HashSet<Prep>)>,
    added: Notify,
    /// How many verdicts wait for the LLM. The workers take jobs in order, so preparing waits while any does.
    verdicts: watch::Sender<usize>,
}

/// Held while a verdict waits for the LLM (`Preparer::verdict`).
pub struct VerdictInFlight<'a>(&'a watch::Sender<usize>);

impl Drop for VerdictInFlight<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

impl Default for Preparer {
    fn default() -> Self {
        Self { queue: Mutex::default(), added: Notify::new(), verdicts: watch::Sender::new(0) }
    }
}

impl Preparer {
    /// Queues a round: every question's spoken form first (each is said before it is answered), then the corrections.
    pub fn round(&self, questions: &[Question]) {
        let speech = questions.iter().map(|q| Prep::Speech(q.question.clone()));
        self.add(speech.chain(questions.iter().cloned().map(Prep::Correction)));
    }

    /// Queues what isn't already waiting or being prepared.
    pub fn add(&self, preps: impl IntoIterator<Item = Prep>) {
        let mut queue = self.lock();
        let (waiting, known) = &mut *queue;
        for prep in preps {
            if known.len() >= MAX_PENDING {
                eprintln!("too many texts to prepare, the rest are spoken as written");
                break;
            }
            if known.insert(prep.clone()) {
                waiting.push_back(prep);
            }
        }
        drop(queue);
        self.added.notify_one();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (VecDeque<Prep>, HashSet<Prep>)> {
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
            let Some(prep) = self.lock().0.pop_front() else {
                self.added.notified().await;
                continue;
            };
            if let Err(e) = self.prepare(&prep, judge, cache, &mut verdicts).await {
                eprintln!("cannot prepare {prep:?}: {e:#}");
            }
            self.lock().1.remove(&prep);
        }
    }

    async fn prepare(
        &self,
        prep: &Prep,
        judge: &dyn Judge,
        cache: &dyn TextCache,
        verdicts: &mut watch::Receiver<usize>,
    ) -> anyhow::Result<()> {
        match prep {
            Prep::Speech(text) => {
                no_verdicts(verdicts).await;
                speakable(judge, cache, text).await?;
            }
            Prep::Correction(q) => {
                no_verdicts(verdicts).await;
                let fact = explain_mistake(judge, cache, q).await?;
                // the frontend says the explanation, or the expected answer when there is none
                let spoken = if fact.is_empty() {
                    vec![q.answer.clone()]
                } else {
                    vec![explanation(&fact, Grade::Wrong), explanation(&fact, Grade::TooGeneral)]
                };
                for text in spoken {
                    no_verdicts(verdicts).await;
                    speakable(judge, cache, &text).await?;
                }
            }
        }
        Ok(())
    }
}

/// Waits until no verdict waits for the LLM: one sent then has only the call that follows ahead of it.
async fn no_verdicts(verdicts: &mut watch::Receiver<usize>) {
    // the sender lives in the `Preparer`, which outlives `run`
    let _ = verdicts.wait_for(|n| *n == 0).await;
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use super::*;
    use crate::{cache::MemoryCache, services::BoxFuture, speakable_if_ready};

    /// Answers the fact prompt with a sentence and every other prompt with a spoken form, and records the prompts.
    #[derive(Default)]
    struct ScriptedJudge(Mutex<Vec<String>>);

    impl Judge for ScriptedJudge {
        fn complete(&self, prompt: String, _: serde_json::Value) -> BoxFuture<'_, anyhow::Result<String>> {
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

    fn canberra() -> Question {
        Question { id: "c".into(), question: "Stolica Australii?".into(), answer: "Canberra".into() }
    }

    /// Runs `preparer` until it has nothing left to do.
    async fn prepare_all(preparer: &Preparer, judge: &ScriptedJudge, cache: &MemoryCache) {
        let done = async {
            while !preparer.lock().1.is_empty() {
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
}
