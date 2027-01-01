//! Choosing the next player by voice in the multiplayer game (`POST /api/choose`, ADR 0054): Whisper hears what the
//! chooser said and the LLM tells which of the listed players it names, or that it is unclear. The app never reads the
//! words itself (AGENTS.md); it only checks that the LLM's pick is one of the listed players. Whisper's hint holds the
//! vocabulary of a choice, and each choice is logged in one line (ADR 0055).

use std::{collections::HashSet, sync::Arc, time::Duration};

use axum::{
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    middleware,
    routing::post,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::{
    fill_prompt, in_background_until, llm_json,
    logging::{self, rounded, secs, CHOICE_LINE},
    object_schema,
    services::{Judge, Purpose},
    stt, AppState, ANSWER_DEADLINE, MAX_AUDIO_JSON_BYTES, MAX_AUDIO_SECS,
};

const CHOOSE_PROMPT: &str = include_str!("../prompts/choose.txt");
const WHISPER_HINT: &str = include_str!("../prompts/choose_whisper.txt");
/// The frontend's MIN_PLAYERS and MAX_PLAYERS (ADR 0051): players are numbered 1 to MAX_PLAYERS.
const MIN_PLAYERS: usize = 2;
const MAX_PLAYERS: usize = 10;
/// The frontend's MAX_NAME_LENGTH.
const MAX_NAME_CHARS: usize = 20;
/// What the LLM answers when the words name nobody, or more than one player.
const UNCLEAR: &str = "unclear";
/// A player's number, or "unclear".
const CHOICE_MAX_TOKENS: u32 = 32;
/// How player 1 to MAX_PLAYERS is said: the number, and the noun for it ("trzy", "trójka"), for Whisper's hint.
const NUMBER_WORDS: [(&str, &str); MAX_PLAYERS] = [
    ("jeden", "jedynka"),
    ("dwa", "dwójka"),
    ("trzy", "trójka"),
    ("cztery", "czwórka"),
    ("pięć", "piątka"),
    ("sześć", "szóstka"),
    ("siedem", "siódemka"),
    ("osiem", "ósemka"),
    ("dziewięć", "dziewiątka"),
    ("dziesięć", "dziesiątka"),
];

pub fn router() -> Router<Arc<AppState>> {
    let choose = post(choose_handler)
        .layer(DefaultBodyLimit::max(MAX_AUDIO_JSON_BYTES))
        .layer(middleware::from_fn(logging::with_request_id));
    Router::new().route("/api/choose", choose)
}

#[derive(Deserialize)]
struct ChooseRequest {
    /// The chooser's words: mono f32 PCM at 16 kHz, as sent to /api/answer.
    audio: Vec<f32>,
    /// The number of the player who chooses.
    chooser: u32,
    /// Every player of the game, those who are out too, so naming one of them can be told apart from naming nobody.
    players: Vec<ChoicePlayer>,
}

#[derive(Clone, Deserialize)]
struct ChoicePlayer {
    /// The number on the player's tile, 1 to MAX_PLAYERS.
    number: u32,
    name: String,
    /// No chances left: they can't be chosen, and the frontend says so.
    #[serde(default)]
    out: bool,
}

#[derive(Debug, PartialEq, Serialize)]
struct ChooseResponse {
    /// What Whisper heard.
    transcript: String,
    /// The number of the player the words name, out or not; null when they name nobody clearly.
    player: Option<u32>,
}

#[derive(Deserialize)]
struct Choice {
    choice: String,
}

/// 400 when the players or the chooser are not a game's, 413 for a recording longer than MAX_AUDIO_SECS; 503 when
/// Whisper or the LLM fail or the LLM gives no answer by ANSWER_DEADLINE.
async fn choose_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChooseRequest>,
) -> Result<Json<ChooseResponse>, StatusCode> {
    let deadline = Instant::now() + ANSWER_DEADLINE;
    check(&req)?;
    let started = Instant::now();
    let (audio_secs, rms) = (req.audio.len() as f64 / stt::SAMPLE_RATE as f64, stt::rms(&req.audio));
    let (players, chooser) = (req.players.len(), req.chooser);
    // one summary line per choice, on failure too; what the player said stays out of the logs (ADR 0027)
    let summary = |transcribe: Option<Duration>, choose: Option<Duration>, result: &str, player: Option<u32>| {
        tracing::info!(
            players,
            chooser,
            audio = rounded(audio_secs, 1),
            rms = rounded(f64::from(rms), 3),
            transcribe = transcribe.map(secs),
            choose = choose.map(secs),
            total = secs(started.elapsed()),
            result,
            player,
            "{CHOICE_LINE}"
        )
    };
    let transcript = match state.stt.transcribe(req.audio, whisper_hint(&req.players)).await {
        Ok(transcript) => transcript,
        Err(e) => {
            tracing::error!("transcription of a choice failed: {e:#}");
            summary(None, None, "error", None);
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
    };
    let transcribed = started.elapsed();
    if transcript.trim().is_empty() {
        summary(Some(transcribed), None, "silence", None);
        return Ok(Json(ChooseResponse { transcript, player: None }));
    }
    let asked = {
        let (state, players, said) = (state.clone(), req.players, transcript.clone());
        async move { ask_choice(state.judge.as_ref(), &players, chooser, &said).await }
    };
    let answered = in_background_until(deadline, asked).await;
    let chosen = Some(started.elapsed() - transcribed);
    match answered {
        Some(Ok(player)) => {
            summary(Some(transcribed), chosen, if player.is_some() { "chosen" } else { "unclear" }, player);
            Ok(Json(ChooseResponse { transcript, player }))
        }
        Some(Err(e)) => {
            tracing::error!("LLM unavailable for a choice: {e:#}");
            summary(Some(transcribed), None, "error", None);
            Err(StatusCode::SERVICE_UNAVAILABLE)
        }
        None => {
            tracing::warn!("no choice within {ANSWER_DEADLINE:?} of the request");
            summary(Some(transcribed), None, "deadline", None);
            Err(StatusCode::SERVICE_UNAVAILABLE)
        }
    }
}

fn check(req: &ChooseRequest) -> Result<(), StatusCode> {
    if req.audio.len() > MAX_AUDIO_SECS * stt::SAMPLE_RATE {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let players = &req.players;
    let numbers: HashSet<u32> = players.iter().map(|p| p.number).collect();
    let valid = (MIN_PLAYERS..=MAX_PLAYERS).contains(&players.len())
        && numbers.len() == players.len()
        && numbers.iter().all(|n| (1..=MAX_PLAYERS as u32).contains(n))
        && players.iter().all(|p| !p.name.trim().is_empty() && p.name.trim().chars().count() <= MAX_NAME_CHARS)
        && players.iter().any(|p| p.number == req.chooser && !p.out);
    if valid { Ok(()) } else { Err(StatusCode::BAD_REQUEST) }
}

/// Whisper's initial prompt: the words a choice is made of, so short ones like "trzy" aren't misheard. The players'
/// names, spelled as the players wrote them, their numbers as digits, as numbers and as nouns ("3", "trzy",
/// "trójka"), and the fixed words of `choose_whisper.txt`.
fn whisper_hint(players: &[ChoicePlayer]) -> String {
    let list = |items: Vec<String>| items.join(", ");
    let words = players.iter().filter_map(|p| NUMBER_WORDS.get(p.number as usize - 1));
    let (numbers, nouns): (Vec<_>, Vec<_>) = words.map(|(number, noun)| (number.to_string(), noun.to_string())).unzip();
    fill_prompt(
        WHISPER_HINT.trim_end(),
        &[
            ("digits", &list(players.iter().map(|p| p.number.to_string()).collect())),
            ("words", &list([numbers, nouns].concat())),
            // the names last, so no slot written in them is filled
            ("names", &list(players.iter().map(|p| p.name.trim().to_string()).collect())),
        ],
    )
}

/// The number of the player `said` names, or `None` when the LLM finds it unclear.
async fn ask_choice(judge: &dyn Judge, players: &[ChoicePlayer], chooser: u32, said: &str)
    -> anyhow::Result<Option<u32>> {
    let prompt = choose_prompt(players, chooser, said);
    let choice = llm_json::<Choice>(judge, Purpose::Choice, &prompt, choice_schema(players), CHOICE_MAX_TOKENS).await?;
    Ok(players.iter().map(|p| p.number).find(|n| n.to_string() == choice.choice))
}

/// The listed players' numbers as text, and "unclear".
fn choice_schema(players: &[ChoicePlayer]) -> serde_json::Value {
    let mut choices: Vec<String> = players.iter().map(|p| p.number.to_string()).collect();
    choices.push(UNCLEAR.to_string());
    object_schema("choice", serde_json::json!({ "type": "string", "enum": choices }))
}

fn choose_prompt(players: &[ChoicePlayer], chooser: u32, said: &str) -> String {
    let players = players
        .iter()
        .map(|p| {
            let state = if p.out { "out" } else if p.number == chooser { "chooser" } else { "playing" };
            format!("<player number=\"{}\" state=\"{state}\">{}</player>", p.number, p.name.trim())
        })
        .collect::<Vec<_>>()
        .join("\n");
    // the player's words last, so no slot written in them is filled
    fill_prompt(CHOOSE_PROMPT, &[("players", &players), ("said", said)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::BoxFuture;

    fn player(number: u32, name: &str, out: bool) -> ChoicePlayer {
        ChoicePlayer { number, name: name.into(), out }
    }

    fn request(chooser: u32, players: Vec<ChoicePlayer>) -> ChooseRequest {
        ChooseRequest { audio: Vec::new(), chooser, players }
    }

    fn three() -> Vec<ChoicePlayer> {
        vec![player(1, "Ania", false), player(2, "Bartek", true), player(3, "Kasia", false)]
    }

    /// Answers every prompt with the same reply.
    struct Replies(&'static str);

    impl Judge for Replies {
        fn complete(&self, _: Purpose, _: String, _: serde_json::Value, _: u32) -> BoxFuture<'_, anyhow::Result<String>> {
            Box::pin(async move { Ok(self.0.to_string()) })
        }

        fn model(&self) -> &str {
            "replies"
        }
    }

    #[test]
    fn the_prompt_lists_every_player_with_their_state_and_ends_with_the_words() {
        let prompt = choose_prompt(&three(), 1, "wybieram {players} Kasię");
        assert!(prompt.contains("<player number=\"1\" state=\"chooser\">Ania</player>"));
        assert!(prompt.contains("<player number=\"2\" state=\"out\">Bartek</player>"));
        assert!(prompt.contains("<player number=\"3\" state=\"playing\">Kasia</player>"));
        assert!(prompt.trim_end().ends_with("<said>wybieram {players} Kasię</said>"), "{prompt}");
        assert!(!prompt.contains("{said}"));
    }

    #[test]
    fn the_prompt_gives_the_maintainers_examples_of_choosing_yourself() {
        assert!(CHOOSE_PROMPT.contains("na siebie"));
        assert!(CHOOSE_PROMPT.contains("wybieram siebie"));
    }

    #[test]
    fn the_schema_allows_only_the_listed_numbers_and_unclear() {
        let schema = choice_schema(&three());
        assert_eq!(schema["properties"]["choice"]["enum"], serde_json::json!(["1", "2", "3", "unclear"]));
        assert_eq!(schema["required"], serde_json::json!(["choice"]));
    }

    #[tokio::test]
    async fn the_llms_pick_is_the_chosen_players_number() {
        let chosen = ask_choice(&Replies(r#"{"choice": "3"}"#), &three(), 1, "Kasia").await.unwrap();
        assert_eq!(chosen, Some(3));
    }

    #[tokio::test]
    async fn an_out_player_can_be_named_so_the_frontend_can_say_so() {
        let chosen = ask_choice(&Replies(r#"{"choice": "2"}"#), &three(), 1, "Bartek").await.unwrap();
        assert_eq!(chosen, Some(2));
    }

    #[tokio::test]
    async fn unclear_or_an_unlisted_number_chooses_nobody() {
        let unclear = ask_choice(&Replies(r#"{"choice": "unclear"}"#), &three(), 1, "hm").await.unwrap();
        assert_eq!(unclear, None);
        let unlisted = ask_choice(&Replies(r#"{"choice": "7"}"#), &three(), 1, "siódemka").await.unwrap();
        assert_eq!(unlisted, None);
    }

    #[tokio::test]
    async fn a_reply_off_the_schema_is_an_error() {
        assert!(ask_choice(&Replies("Kasia"), &three(), 1, "Kasia").await.is_err());
    }

    #[test]
    fn a_game_of_players_with_an_active_chooser_passes_the_check() {
        assert_eq!(check(&request(3, three())), Ok(()));
    }

    #[test]
    fn the_check_refuses_what_no_game_sends() {
        let bad = [
            request(2, three()),                                                  // the chooser is out
            request(4, three()),                                                  // the chooser isn't listed
            request(1, vec![player(1, "Ania", false)]),                           // one player
            request(1, vec![player(1, "Ania", false), player(1, "Bartek", false)]), // a number twice
            request(1, vec![player(1, "Ania", false), player(11, "Bartek", false)]), // a number too big
            request(1, vec![player(0, "Ania", false), player(1, "Bartek", false)]),  // a number too small
            request(1, vec![player(1, "Ania", false), player(2, "  ", false)]),      // a blank name
            request(1, vec![player(1, "Ania", false), player(2, &"x".repeat(21), false)]), // a name too long
            request(1, (1..=11).map(|n| player(n, "X", false)).collect()),        // too many players
        ];
        for req in bad {
            assert_eq!(check(&req), Err(StatusCode::BAD_REQUEST));
        }
    }

    #[test]
    fn a_recording_longer_than_the_answers_is_too_large() {
        let mut req = request(1, three());
        req.audio = vec![0.0; MAX_AUDIO_SECS * stt::SAMPLE_RATE + 1];
        assert_eq!(check(&req), Err(StatusCode::PAYLOAD_TOO_LARGE));
    }

    #[test]
    fn whisper_hears_the_names_as_written_and_the_numbers_of_the_players_in_the_game() {
        assert_eq!(
            whisper_hint(&[player(1, " Ania ", false), player(2, "Bartek", true), player(3, "{digits}", false)]),
            "Ania, Bartek, {digits}. Gracz numer 1, 2, 3: jeden, dwa, trzy, jedynka, dwójka, trójka. \
             Wybieram gracza numer, na siebie, siebie, przeciwnik."
        );
    }

    #[test]
    fn every_player_number_has_its_words() {
        let players: Vec<_> = (1..=MAX_PLAYERS as u32).map(|n| player(n, "X", false)).collect();
        assert!(whisper_hint(&players).contains("10: jeden,"), "{}", whisper_hint(&players));
        assert!(whisper_hint(&players).contains("dziesięć, jedynka,"));
        assert!(whisper_hint(&players).contains("dziesiątka."));
    }
}
