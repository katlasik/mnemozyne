//! LLM tools of the questions page: suggest tags for a question, check it, rephrase it for speech, and tag every
//! untagged question in a background job. The task text is in `prompts/*.txt`; every reply is JSON constrained by a
//! schema, and the code only moves the strings it gets.

use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};

use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::{
    db::{self, TagInfo, MAX_TAG_CHARS},
    fill_prompt, llm_json, services::Purpose, AppState, ADMIN_MAX_TOKENS, Question,
};

const AUTOTAG_PROMPT: &str = include_str!("../../prompts/autotag.txt");
const CHECK_PROMPT: &str = include_str!("../../prompts/check.txt");
const REPHRASE_PROMPT: &str = include_str!("../../prompts/rephrase.txt");

/// Most existing tags suggested for one question.
const MAX_SUGGESTED_TAGS: usize = 3;
/// How many rephrasings are asked for.
const MIN_REPHRASINGS: usize = 2;
const MAX_REPHRASINGS: usize = 3;
/// The bulk job gives up after this many questions in a row fail: Ollama is then most likely down or not answering.
const MAX_FAILURES_IN_A_ROW: u32 = 5;

/// The question as it stands in the editor's form (not necessarily saved).
#[derive(Debug, Deserialize)]
pub struct Draft {
    pub question: String,
    pub answer: String,
    /// The form's current tags; only a hint for auto-tagging.
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Draft {
    /// `None` when the question or the answer is blank: there is nothing to ask about.
    pub fn validated(self) -> Option<Draft> {
        let question = self.question.trim().to_string();
        let answer = self.answer.trim().to_string();
        (!question.is_empty() && !answer.is_empty()).then_some(Draft { question, answer, tags: self.tags })
    }
}

impl From<Question> for Draft {
    fn from(q: Question) -> Draft {
        Draft { question: q.question, answer: q.answer, tags: Vec::new() }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Auto-tagging

// The model writes a reply's fields in the order the schema lists them, and serde_json lists object keys sorted by
// name. So the reply fields are named to sort in the order the model should decide them (existing tags before a new
// one, problems before the verdict, the question before the answer's form), and renamed for the API on the way in.

/// Tags the LLM chose: existing ones, and possibly one new tag.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct TagSuggestion {
    #[serde(rename(deserialize = "existing_tags"))]
    pub tags: Vec<String>,
    pub new_tag: Option<String>,
}

impl TagSuggestion {
    /// Keeps only existing tags (exact names, each once, at most `MAX_SUGGESTED_TAGS`) and a valid new tag; a "new"
    /// tag that already exists joins the existing ones.
    fn checked(self, known: &[TagInfo]) -> TagSuggestion {
        let exists = |name: &str| known.iter().any(|t| t.name == name);
        let mut tags: Vec<String> = Vec::new();
        for tag in self.tags {
            if exists(&tag) && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        let mut new_tag = self.new_tag.as_deref().and_then(db::valid_tag);
        if let Some(name) = new_tag.take_if(|name| exists(name)) {
            if !tags.contains(&name) {
                tags.push(name);
            }
        }
        tags.truncate(MAX_SUGGESTED_TAGS);
        TagSuggestion { tags, new_tag }
    }
}

/// One line per tag: `- name: description`, or `- name` without a description.
fn tag_lines(known: &[TagInfo]) -> String {
    let line = |t: &TagInfo| match &t.description {
        Some(d) => format!("- {}: {d}", t.name),
        None => format!("- {}", t.name),
    };
    known.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn autotag_prompt(draft: &Draft, known: &[TagInfo]) -> String {
    let max_tags = MAX_SUGGESTED_TAGS.to_string();
    let max_chars = MAX_TAG_CHARS.to_string();
    fill_prompt(
        AUTOTAG_PROMPT,
        &[
            ("max_tags", &max_tags),
            ("max_chars", &max_chars),
            ("tags", &tag_lines(known)),
            ("question", &draft.question),
            ("answer", &draft.answer),
            ("current_tags", &draft.tags.join(", ")),
        ],
    )
}

/// Existing tags limited to the known names (none when there are no tags yet), then a new tag or null.
fn autotag_schema(known: &[TagInfo]) -> serde_json::Value {
    let names: Vec<&str> = known.iter().map(|t| t.name.as_str()).collect();
    let tags = if names.is_empty() {
        serde_json::json!({ "type": "array", "maxItems": 0 })
    } else {
        serde_json::json!({ "type": "array", "items": { "type": "string", "enum": names }, "maxItems": MAX_SUGGESTED_TAGS })
    };
    serde_json::json!({
        "type": "object",
        "properties": { "existing_tags": tags, "new_tag": { "type": ["string", "null"] } },
        "required": ["existing_tags", "new_tag"],
        "additionalProperties": false
    })
}

/// Tags for the question, chosen by the LLM from `known`.
pub async fn suggest_tags(state: &AppState, draft: &Draft, known: &[TagInfo]) -> anyhow::Result<TagSuggestion> {
    let (prompt, schema) = (autotag_prompt(draft, known), autotag_schema(known));
    let reply: TagSuggestion = llm_json(state.judge.as_ref(), Purpose::Tags, &prompt, schema, ADMIN_MAX_TOKENS).await?;
    Ok(reply.checked(known))
}

// ---------------------------------------------------------------------------------------------------------------------
// Checking

/// The LLM's review of a question: what is wrong with it and how to fix it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckReport {
    /// No problem found.
    #[serde(rename(deserialize = "valid"))]
    pub ok: bool,
    pub problems: Vec<String>,
    pub suggested_question: Option<String>,
    pub suggested_answer: Option<String>,
}

impl CheckReport {
    /// Drops a "suggestion" that is the text as it already is. The verdict is final: the model writes it last, after
    /// the problems, and when it finds the question valid any problems it listed are dropped (it sometimes lists one
    /// only to say it is none).
    fn checked(self, draft: &Draft) -> CheckReport {
        if self.ok {
            return CheckReport { ok: true, problems: Vec::new(), suggested_question: None, suggested_answer: None };
        }
        let changed = |suggested: Option<String>, current: &str| suggested.filter(|s| s.trim() != current);
        CheckReport {
            suggested_question: changed(self.suggested_question, &draft.question),
            suggested_answer: changed(self.suggested_answer, &draft.answer),
            ..self
        }
    }
}

fn check_prompt(draft: &Draft) -> String {
    fill_prompt(CHECK_PROMPT, &[("question", &draft.question), ("answer", &draft.answer)])
}

/// The problems come first, then the fixes, then the verdict, so the model decides on it after listing what it found.
fn check_schema() -> serde_json::Value {
    let text_or_null = serde_json::json!({ "type": ["string", "null"] });
    serde_json::json!({
        "type": "object",
        "properties": {
            "problems": { "type": "array", "items": { "type": "string" } },
            "suggested_answer": text_or_null,
            "suggested_question": text_or_null,
            "valid": { "type": "boolean" }
        },
        "required": ["problems", "suggested_answer", "suggested_question", "valid"],
        "additionalProperties": false
    })
}

pub async fn check(state: &AppState, draft: &Draft) -> anyhow::Result<CheckReport> {
    let judge = state.judge.as_ref();
    let prompt = check_prompt(draft);
    let reply: CheckReport = llm_json(judge, Purpose::Check, &prompt, check_schema(), ADMIN_MAX_TOKENS).await?;
    Ok(reply.checked(draft))
}

// ---------------------------------------------------------------------------------------------------------------------
// Rephrasing

/// One rewording of the question, with the answer in the form it needs.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Rephrasing {
    pub question: String,
    #[serde(rename(deserialize = "right_answer"))]
    pub answer: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Rephrasings {
    pub options: Vec<Rephrasing>,
}

fn rephrase_prompt(draft: &Draft) -> String {
    let (min, max) = (MIN_REPHRASINGS.to_string(), MAX_REPHRASINGS.to_string());
    fill_prompt(
        REPHRASE_PROMPT,
        &[("min_options", &min), ("max_options", &max), ("question", &draft.question), ("answer", &draft.answer)],
    )
}

fn rephrase_schema() -> serde_json::Value {
    let option = serde_json::json!({
        "type": "object",
        "properties": { "question": { "type": "string" }, "right_answer": { "type": "string" } },
        "required": ["question", "right_answer"],
        "additionalProperties": false
    });
    serde_json::json!({
        "type": "object",
        "properties": {
            "options": { "type": "array", "items": option, "minItems": MIN_REPHRASINGS, "maxItems": MAX_REPHRASINGS }
        },
        "required": ["options"],
        "additionalProperties": false
    })
}

pub async fn rephrase(state: &AppState, draft: &Draft) -> anyhow::Result<Rephrasings> {
    let judge = state.judge.as_ref();
    let prompt = rephrase_prompt(draft);
    let reply: Rephrasings = llm_json(judge, Purpose::Rephrase, &prompt, rephrase_schema(), ADMIN_MAX_TOKENS).await?;
    Ok(reply.checked(draft))
}

impl Rephrasings {
    /// Drops an "option" that is the question as it already is, and any beyond `MAX_REPHRASINGS`.
    fn checked(mut self, draft: &Draft) -> Rephrasings {
        self.options.retain(|o| o.question.trim() != draft.question);
        self.options.truncate(MAX_REPHRASINGS);
        self
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The bulk auto-tagging job

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Never started since the server started.
    #[default]
    Idle,
    Running,
    /// Asked to stop; it does after the current question.
    Stopping,
    Stopped,
    Finished,
    /// Gave up after `MAX_FAILURES_IN_A_ROW` failures in a row.
    Failed,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct JobStatus {
    pub state: JobState,
    /// Questions handled so far, of `total`.
    pub done: usize,
    pub total: usize,
    /// Questions that got at least one tag.
    pub tagged: usize,
    /// Questions the LLM or the database failed on.
    pub failed: usize,
}

/// One auto-tagging run at a time; its progress lives in memory only, so a server restart forgets it.
pub struct Job {
    status: Mutex<JobStatus>,
    stop: AtomicBool,
}

/// The server's job.
pub static JOB: Job = Job::new();

impl Job {
    pub const fn new() -> Job {
        let idle = JobStatus { state: JobState::Idle, done: 0, total: 0, tagged: 0, failed: 0 };
        Job { status: Mutex::new(idle), stop: AtomicBool::new(false) }
    }

    fn update(&self, change: impl FnOnce(&mut JobStatus)) -> JobStatus {
        let mut status = self.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        change(&mut status);
        *status
    }

    pub fn status(&self) -> JobStatus {
        self.update(|_| {})
    }

    /// Starts a run over `total` questions; `None` when one is already running.
    pub fn try_start(&self, total: usize) -> Option<JobStatus> {
        let mut started = false;
        let status = self.update(|s| {
            if !matches!(s.state, JobState::Running | JobState::Stopping) {
                *s = JobStatus { state: JobState::Running, total, ..JobStatus::default() };
                started = true;
            }
        });
        if started {
            self.stop.store(false, Ordering::SeqCst);
        }
        started.then_some(status)
    }

    /// Asks a running job to stop after the current question.
    pub fn request_stop(&self) -> JobStatus {
        self.stop.store(true, Ordering::SeqCst);
        self.update(|s| {
            if s.state == JobState::Running {
                s.state = JobState::Stopping;
            }
        })
    }

    fn end(&self, state: JobState) {
        self.update(|s| s.state = state);
    }
}

/// Tags the questions `ids`, one at a time, with the tags `tag` picks for each; a question that got tags in the
/// meantime, or was deleted, is left alone. Ends the job as finished, stopped or failed.
pub async fn run_job<F, Fut>(pool: &PgPool, job: &Job, ids: Vec<String>, tag: F)
where
    F: Fn(Question) -> Fut,
    Fut: Future<Output = anyhow::Result<Vec<String>>>,
{
    let mut failures_in_a_row = 0;
    for id in ids {
        if job.stop.load(Ordering::SeqCst) {
            return job.end(JobState::Stopped);
        }
        let result: anyhow::Result<u64> = async {
            let Some(question) = db::get_question(pool, &id).await? else { return Ok(0) };
            let tags = tag(question).await?;
            Ok(db::tag_untagged_question(pool, &id, &tags).await?)
        }
        .await;
        let failed = result.as_ref().is_err();
        if let Err(e) = &result {
            tracing::warn!("auto-tagging question {id} failed: {e:#}");
            failures_in_a_row += 1;
        } else {
            failures_in_a_row = 0;
        }
        job.update(|s| {
            s.done += 1;
            s.tagged += usize::from(result.is_ok_and(|n| n > 0));
            s.failed += usize::from(failed);
        });
        if failures_in_a_row >= MAX_FAILURES_IN_A_ROW {
            return job.end(JobState::Failed);
        }
    }
    job.end(JobState::Finished);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::QuestionInput;

    fn info(name: &str, description: Option<&str>) -> TagInfo {
        TagInfo { name: name.into(), description: description.map(str::to_string), count: 0 }
    }

    fn draft(question: &str, answer: &str, tags: &[&str]) -> Draft {
        Draft { question: question.into(), answer: answer.into(), tags: tags.iter().map(|t| t.to_string()).collect() }
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// No `{slot}` is left over (it would reach the model as is), and every value made it in.
    fn assert_all_slots_filled(prompt: &str, values: &[&str]) {
        let slot = |part: &str| {
            let name = part.split('}').next().unwrap_or_default();
            part.contains('}') && !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        };
        assert!(!prompt.split('{').skip(1).any(slot), "{prompt}");
        for value in values {
            assert!(prompt.contains(value), "{value} missing in {prompt}");
        }
    }

    #[test]
    fn prompts_have_every_slot_filled() {
        let known = [info("geografia", Some("kraje, miasta, rzeki")), info("sport", None)];
        let d = draft("Stolica Peru?", "Lima", &["historia"]);
        assert_all_slots_filled(
            &autotag_prompt(&d, &known),
            &["Stolica Peru?", "Lima", "- geografia: kraje, miasta, rzeki\n- sport", "historia"],
        );
        assert_all_slots_filled(&check_prompt(&d), &["Stolica Peru?", "Lima"]);
        assert_all_slots_filled(&rephrase_prompt(&d), &["Stolica Peru?", "Lima"]);
    }

    #[test]
    fn prompts_name_their_limits() {
        let d = draft("Q?", "a", &[]);
        let autotag = autotag_prompt(&d, &[]);
        assert!(autotag.contains(&format!("najwyżej {MAX_SUGGESTED_TAGS}")), "{autotag}");
        assert!(autotag.contains(&format!("najwyżej {MAX_TAG_CHARS} znaków")), "{autotag}");
        assert!(rephrase_prompt(&d).contains(&format!("od {MIN_REPHRASINGS} do {MAX_REPHRASINGS}")));
    }

    #[test]
    fn the_autotag_schema_allows_only_known_tags() {
        let schema = autotag_schema(&[info("geografia", None), info("sport", None)]);
        let tags = &schema["properties"]["existing_tags"];
        assert_eq!(tags["items"]["enum"], serde_json::json!(["geografia", "sport"]));
        assert_eq!(tags["maxItems"], MAX_SUGGESTED_TAGS);
        // without tags there is nothing to choose from
        let none = &autotag_schema(&[])["properties"]["existing_tags"];
        assert_eq!(*none, serde_json::json!({ "type": "array", "maxItems": 0 }));
    }

    /// The property names in the order the model sees (and writes) them, which must also be the required list.
    fn field_order(schema: &serde_json::Value) -> Vec<String> {
        let keys: Vec<String> = schema["properties"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(schema["required"], serde_json::json!(keys));
        keys
    }

    #[test]
    fn schemas_list_the_fields_in_the_order_the_model_should_decide_them() {
        assert_eq!(field_order(&autotag_schema(&[info("sport", None)])), ["existing_tags", "new_tag"]);
        assert_eq!(field_order(&check_schema()), ["problems", "suggested_answer", "suggested_question", "valid"]);
        assert_eq!(field_order(&rephrase_schema()["properties"]["options"]["items"]), ["question", "right_answer"]);
    }

    #[test]
    fn the_rephrase_schema_asks_for_two_or_three_options() {
        let options = &rephrase_schema()["properties"]["options"];
        assert_eq!((options["minItems"].as_u64(), options["maxItems"].as_u64()), (Some(2), Some(3)));
    }

    #[test]
    fn replies_matching_the_schemas_deserialize_and_serialize_with_the_api_names() {
        let tags: TagSuggestion = serde_json::from_str(r#"{"existing_tags": ["sport"], "new_tag": null}"#).unwrap();
        assert_eq!(tags, TagSuggestion { tags: strings(&["sport"]), new_tag: None });
        assert_eq!(serde_json::to_value(&tags).unwrap(), serde_json::json!({ "tags": ["sport"], "new_tag": null }));

        let report: CheckReport = serde_json::from_str(
            r#"{"problems": ["Literówka."], "suggested_answer": null, "suggested_question": "Q?", "valid": false}"#,
        )
        .unwrap();
        assert_eq!((report.ok, report.problems.len(), report.suggested_question.as_deref()), (false, 1, Some("Q?")));
        assert_eq!(serde_json::to_value(&report).unwrap()["ok"], false);

        let options: Rephrasings = serde_json::from_str(
            r#"{"options": [{"question": "A?", "right_answer": "a"}, {"question": "B?", "right_answer": "b"}]}"#,
        )
        .unwrap();
        assert_eq!(options.options[1], Rephrasing { question: "B?".into(), answer: "b".into() });
        let sent = serde_json::to_value(&options).unwrap();
        assert_eq!(sent["options"][0], serde_json::json!({ "question": "A?", "answer": "a" }));
    }

    #[test]
    fn a_suggestion_keeps_only_known_tags_and_a_valid_new_one() {
        let known = [info("geografia", None), info("sport", None)];
        let reply = |tags: &[&str], new_tag: Option<&str>| TagSuggestion {
            tags: strings(tags),
            new_tag: new_tag.map(str::to_string),
        };
        let checked = reply(&["sport", "nieznany", "sport", "Sport"], Some(" astronomia ")).checked(&known);
        assert_eq!(checked, reply(&["sport"], Some("astronomia")));
        // a "new" tag that exists is an existing one
        assert_eq!(reply(&[], Some("geografia")).checked(&known), reply(&["geografia"], None));
        // an invalid new tag is dropped
        assert_eq!(reply(&[], Some("a, b")).checked(&known), reply(&[], None));
        assert_eq!(reply(&[], Some(&"x".repeat(MAX_TAG_CHARS + 1))).checked(&known), reply(&[], None));
    }

    #[test]
    fn a_check_drops_suggestions_that_change_nothing() {
        let report = CheckReport {
            ok: false,
            problems: strings(&["Odpowiedź jest za ogólna."]),
            suggested_question: Some("Stolica Peru?".into()),
            suggested_answer: Some("Lima, stolica".into()),
        };
        let checked = report.checked(&draft("Stolica Peru?", "Lima", &[]));
        assert_eq!((checked.suggested_question, checked.suggested_answer.as_deref()), (None, Some("Lima, stolica")));
    }

    #[test]
    fn a_valid_verdict_drops_the_problems_listed_before_it() {
        let report = CheckReport {
            ok: true,
            problems: strings(&["Nazwa jest zapisana poprawnie; problem nie występuje."]),
            suggested_question: Some("Inne pytanie?".into()),
            suggested_answer: None,
        };
        let expected = CheckReport { ok: true, problems: Vec::new(), suggested_question: None, suggested_answer: None };
        assert_eq!(report.checked(&draft("Q?", "a", &[])), expected);
    }

    #[test]
    fn rephrasings_drop_the_unchanged_question_and_extra_options() {
        let option = |q: &str| Rephrasing { question: q.into(), answer: "Lima".into() };
        let options = vec![option("Stolica Peru? "), option("A?"), option("B?"), option("C?"), option("D?")];
        let checked = Rephrasings { options }.checked(&draft("Stolica Peru?", "Lima", &[]));
        assert_eq!(checked.options, vec![option("A?"), option("B?"), option("C?")]);
    }

    #[test]
    fn a_draft_needs_a_question_and_an_answer() {
        assert!(draft(" ", "a", &[]).validated().is_none());
        assert!(draft("Q?", "", &[]).validated().is_none());
        let d = draft(" Q? ", " a ", &[]).validated().unwrap();
        assert_eq!((d.question.as_str(), d.answer.as_str()), ("Q?", "a"));
    }

    #[test]
    fn only_one_job_runs_at_a_time() {
        let job = Job::new();
        assert_eq!(job.status().state, JobState::Idle);
        assert_eq!(job.try_start(3).unwrap().total, 3);
        assert!(job.try_start(5).is_none());
        assert_eq!(job.request_stop().state, JobState::Stopping);
        assert!(job.try_start(5).is_none());
        job.end(JobState::Stopped);
        let restarted = job.try_start(5).unwrap();
        assert_eq!((restarted.state, restarted.total, restarted.done), (JobState::Running, 5, 0));
    }

    async fn add(pool: &PgPool, question: &str, tags: &[&str]) -> String {
        let input = QuestionInput { question: question.into(), answer: "a".into(), tags: strings(tags) };
        db::create(pool, input).await.unwrap().id
    }

    #[sqlx::test]
    async fn the_job_tags_only_untagged_questions_with_existing_tags(pool: PgPool) {
        db::create_tag(&pool, db::TagInput { name: "sport".into(), description: None }).await.unwrap();
        add(&pool, "A?", &[]).await;
        add(&pool, "B?", &["historia"]).await;
        add(&pool, "C?", &[]).await;
        add(&pool, "D?", &[]).await;
        let ids = db::untagged_question_ids(&pool).await.unwrap();
        assert_eq!(ids.len(), 3);

        let job = Job::new();
        job.try_start(ids.len()).unwrap();
        let asked = Mutex::new(Vec::new());
        run_job(&pool, &job, ids, |q: Question| {
            asked.lock().unwrap().push(q.question.clone());
            async move {
                match q.question.as_str() {
                    "A?" => Ok(strings(&["sport", "wymyślony"])),
                    "C?" => Ok(Vec::new()),
                    _ => anyhow::bail!("ollama down"),
                }
            }
        })
        .await;

        assert_eq!(*asked.lock().unwrap(), ["A?", "C?", "D?"]);
        let status = job.status();
        assert_eq!(status, JobStatus { state: JobState::Finished, done: 3, total: 3, tagged: 1, failed: 1 });
        let tagged: Vec<_> = db::all_tags(&pool).await.unwrap().into_iter().map(|t| (t.name, t.count)).collect();
        assert_eq!(tagged, vec![("historia".into(), 1), ("sport".into(), 1)]);
        assert_eq!(db::untagged_question_ids(&pool).await.unwrap().len(), 2);
    }

    #[sqlx::test]
    async fn a_stopped_job_ends_before_the_next_question(pool: PgPool) {
        add(&pool, "A?", &[]).await;
        add(&pool, "B?", &[]).await;
        let ids = db::untagged_question_ids(&pool).await.unwrap();
        let job = Job::new();
        job.try_start(ids.len()).unwrap();
        run_job(&pool, &job, ids, |_| {
            job.request_stop();
            async { Ok(Vec::new()) }
        })
        .await;
        assert_eq!((job.status().state, job.status().done), (JobState::Stopped, 1));
    }

    #[sqlx::test]
    async fn the_job_gives_up_when_every_question_fails(pool: PgPool) {
        for i in 0..MAX_FAILURES_IN_A_ROW + 2 {
            add(&pool, &format!("Q{i}?"), &[]).await;
        }
        let ids = db::untagged_question_ids(&pool).await.unwrap();
        let job = Job::new();
        job.try_start(ids.len()).unwrap();
        run_job(&pool, &job, ids, |_| async { anyhow::bail!("ollama down") }).await;
        let status = job.status();
        let gave_up_after = MAX_FAILURES_IN_A_ROW as usize;
        assert_eq!((status.state, status.done, status.failed), (JobState::Failed, gave_up_after, gave_up_after));
    }
}
