//! Text normalization for Polish speech synthesis.
//!
//! Piper spells Roman numerals letter by letter ("XX" → "iks iks"), so they are rewritten as
//! ordinal words in the right gender and case: "w XX wieku" → "w dwudziestym wieku",
//! "Elżbiety II" → "Elżbiety drugiej". The case is read from the noun that follows ("wieku",
//! "wojnie", …) or, for rulers, from the ending of the preceding name. Only numerals made of
//! I, V and X up to 39 are touched, so letters like "witamina D" or "promienie X" stay letters.

/// Grammatical form an ordinal adjective is put in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    /// masculine nominative (and inanimate accusative): "dwudziesty"
    MNom,
    /// masculine genitive (and animate accusative): "dwudziestego"
    MGen,
    /// masculine dative: "dwudziestemu"
    MDat,
    /// masculine locative and instrumental: "dwudziestym"
    MLoc,
    /// feminine nominative: "druga"
    FNom,
    /// feminine genitive, dative, locative: "drugiej"
    FGen,
    /// feminine accusative and instrumental: "drugą"
    FAcc,
}

#[derive(Clone, Copy)]
enum Stem {
    /// pierwszy, czwarty, … dwudziesty
    Hard,
    /// drugi
    Velar,
    /// trzeci
    Soft,
}

fn ordinal_stem(n: u32) -> (&'static str, Stem) {
    match n {
        1 => ("pierwsz", Stem::Hard),
        2 => ("drug", Stem::Velar),
        3 => ("trzec", Stem::Soft),
        4 => ("czwart", Stem::Hard),
        5 => ("piąt", Stem::Hard),
        6 => ("szóst", Stem::Hard),
        7 => ("siódm", Stem::Hard),
        8 => ("ósm", Stem::Hard),
        9 => ("dziewiąt", Stem::Hard),
        10 => ("dziesiąt", Stem::Hard),
        11 => ("jedenast", Stem::Hard),
        12 => ("dwunast", Stem::Hard),
        13 => ("trzynast", Stem::Hard),
        14 => ("czternast", Stem::Hard),
        15 => ("piętnast", Stem::Hard),
        16 => ("szesnast", Stem::Hard),
        17 => ("siedemnast", Stem::Hard),
        18 => ("osiemnast", Stem::Hard),
        19 => ("dziewiętnast", Stem::Hard),
        20 => ("dwudziest", Stem::Hard),
        30 => ("trzydziest", Stem::Hard),
        _ => unreachable!("no single-word ordinal for {n}"),
    }
}

fn inflect(n: u32, form: Form) -> String {
    let (stem, kind) = ordinal_stem(n);
    let ending = match (kind, form) {
        (Stem::Hard, Form::MNom) => "y",
        (Stem::Hard, Form::MGen) => "ego",
        (Stem::Hard, Form::MDat) => "emu",
        (Stem::Hard, Form::MLoc) => "ym",
        (Stem::Hard, Form::FNom) => "a",
        (Stem::Hard, Form::FGen) => "ej",
        (Stem::Hard, Form::FAcc) => "ą",
        (_, Form::MNom) => "i",
        (_, Form::MGen) => "iego",
        (_, Form::MDat) => "iemu",
        (_, Form::MLoc) => "im",
        (Stem::Velar, Form::FNom) => "a",
        (Stem::Soft, Form::FNom) => "ia",
        (_, Form::FGen) => "iej",
        (Stem::Velar, Form::FAcc) => "ą",
        (Stem::Soft, Form::FAcc) => "ią",
    };
    format!("{stem}{ending}")
}

/// 1..=39 as ordinal words; compound ordinals inflect both parts ("dwudziestego pierwszego").
fn ordinal(n: u32, form: Form) -> String {
    match n {
        1..=20 | 30 => inflect(n, form),
        _ => format!("{} {}", inflect(n / 10 * 10, form), inflect(n % 10, form)),
    }
}

/// Value of a canonical Roman numeral made of I, V and X only (1..=39); None otherwise.
fn roman_value(s: &str) -> Option<u32> {
    if s.is_empty() || !s.chars().all(|c| matches!(c, 'I' | 'V' | 'X')) {
        return None;
    }
    let digit = |c| match c {
        'I' => 1,
        'V' => 5,
        _ => 10,
    };
    let chars: Vec<u32> = s.chars().map(digit).collect();
    let mut total = 0;
    for (i, &v) in chars.iter().enumerate() {
        if chars.get(i + 1).is_some_and(|&next| next > v) {
            total -= v as i32;
        } else {
            total += v as i32;
        }
    }
    let n = u32::try_from(total).ok().filter(|n| (1..=39).contains(n))?;
    // reject non-canonical spellings such as "IIII" or "VX" (more likely abbreviations)
    (to_roman(n) == s).then_some(n)
}

fn to_roman(mut n: u32) -> String {
    let mut out = String::new();
    for (v, s) in [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

/// Nouns that commonly follow an ordinal numeral, by stem, and whether they are feminine.
const NOUNS: [(&str, bool); 13] = [
    ("wiek", false),
    ("tysiącleci", false),
    ("korpus", false),
    ("rozbi", false),
    ("triumwirat", false),
    ("sobór", false),
    ("sobor", false), // soboru — not "sob", which would catch "Sobieskiego"
    ("zjazd", false),
    ("wojn", true),
    ("rzecz", true), // Rzeczpospolita, Rzeczypospolitej
    ("księg", true),
    ("krucjat", true),
    ("dynasti", true),
];

/// Feminine first names that take a regnal number.
const FEMININE_NAMES: [&str; 10] = [
    "elżbiet", "katarzyn", "mari", "ann", "wiktori", "izabel", "jadwig", "krystyn", "małgorzat", "joann",
];

fn feminine_form(word: &str) -> Form {
    if word.ends_with('a') {
        Form::FNom
    } else if word.ends_with('ę') || word.ends_with('ą') {
        Form::FAcc
    } else {
        Form::FGen // -y, -i, -ie, -ej
    }
}

/// `after_w`: the phrase is governed by "w"/"we", which makes "-u" locative ("w XX wieku").
fn masculine_form(word: &str, after_w: bool) -> Form {
    if word.ends_with("owi") {
        Form::MDat
    } else if word.ends_with("em") || word.ends_with("ie") || word.ends_with("ze") {
        Form::MLoc
    } else if word.ends_with('u') {
        if after_w { Form::MLoc } else { Form::MGen }
    } else if word.ends_with('a') {
        Form::MGen
    } else {
        Form::MNom
    }
}

fn noun_form(word: &str, after_w: bool) -> Option<Form> {
    let lower = word.to_lowercase();
    let &(_, feminine) = NOUNS.iter().find(|(stem, _)| lower.starts_with(stem))?;
    Some(if feminine { feminine_form(&lower) } else { masculine_form(&lower, after_w) })
}

fn name_form(word: &str) -> Option<Form> {
    let mut chars = word.chars();
    if !chars.next().is_some_and(char::is_uppercase) || !chars.all(char::is_alphabetic) {
        return None;
    }
    let lower = word.to_lowercase();
    Some(if FEMININE_NAMES.iter().any(|stem| lower.starts_with(stem)) {
        feminine_form(&lower)
    } else {
        masculine_form(&lower, false)
    })
}

/// Words that join numerals in ranges and lists: "XIX i XX wieku", "od XIII do XV wieku".
fn is_connector(word: &str) -> bool {
    matches!(word, "i" | "do" | "a" | "oraz" | "lub" | "czy" | "albo" | "-" | "–" | "—")
}

const PUNCTUATION: &[char] = &[',', '.', ';', ':', '?', '!', '„', '”', '"', '(', ')', '«', '»'];

fn core(token: &str) -> &str {
    token.trim_matches(PUNCTUATION)
}

/// Rewrites Roman numerals as spoken Polish ordinals.
pub fn expand_roman_numerals(text: &str) -> String {
    let tokens: Vec<&str> = text.split(' ').collect();
    let cores: Vec<&str> = tokens.iter().map(|t| core(t)).collect();
    let is_numeral = |i: usize| roman_value(cores[i]).is_some();

    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    for (i, token) in tokens.iter().enumerate() {
        let Some(n) = roman_value(cores[i]) else {
            out.push(token.to_string());
            continue;
        };

        // first word before the chain of numerals and connectors this numeral belongs to
        let mut start = i;
        while start > 0 && (is_numeral(start - 1) || is_connector(cores[start - 1])) {
            start -= 1;
        }
        let before = start.checked_sub(1).map(|j| cores[j]);
        let after_w = before.is_some_and(|w| matches!(w.to_lowercase().as_str(), "w" | "we"));

        // first word after the chain
        let mut end = i + 1;
        while end < cores.len() && (is_numeral(end) || is_connector(cores[end])) {
            end += 1;
        }
        let noun = cores.get(end).and_then(|w| noun_form(w, after_w));
        // a regnal number follows the name directly ("Jana III Sobieskiego")
        let name = if start == i { before.and_then(name_form) } else { None };

        let form = match (noun, name) {
            (Some(f), _) | (None, Some(f)) => f,
            // "w XX" with the noun left out
            (None, None) if after_w && cores[i].len() > 1 => Form::MLoc,
            // a lone "I", "V" or "X" is more likely a letter
            (None, None) if cores[i].len() > 1 => Form::MNom,
            (None, None) => {
                out.push(token.to_string());
                continue;
            }
        };
        out.push(token.replacen(cores[i], &ordinal(n, form), 1));
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::expand_roman_numerals as expand;

    #[test]
    fn centuries_follow_the_case_of_wiek() {
        assert_eq!(expand("XX wiek"), "dwudziesty wiek");
        assert_eq!(expand("w XX wieku"), "w dwudziestym wieku");
        assert_eq!(expand("W XV wieku powstał"), "W piętnastym wieku powstał");
        assert_eq!(expand("koniec XVIII wieku"), "koniec osiemnastego wieku");
        assert_eq!(expand("od XVII wieku"), "od siedemnastego wieku");
        assert_eq!(expand("w XXI wieku"), "w dwudziestym pierwszym wieku");
        assert_eq!(expand("I wiek"), "pierwszy wiek");
        assert_eq!(expand("III wiek"), "trzeci wiek");
    }

    #[test]
    fn ranges_share_the_noun() {
        assert_eq!(expand("przełomu XIV i XV wieku"), "przełomu czternastego i piętnastego wieku");
        assert_eq!(expand("w XIX i XX wieku"), "w dziewiętnastym i dwudziestym wieku");
        assert_eq!(expand("od XIII do XV wieku"), "od trzynastego do piętnastego wieku");
    }

    #[test]
    fn feminine_nouns() {
        assert_eq!(expand("po II wojnie"), "po drugiej wojnie");
        assert_eq!(expand("w czasie I wojny światowej"), "w czasie pierwszej wojny światowej");
        assert_eq!(expand("przed II wojną"), "przed drugą wojną");
        assert_eq!(expand("prezydenta II Rzeczypospolitej"), "prezydenta drugiej Rzeczypospolitej");
        assert_eq!(expand("III Rzeczpospolita"), "trzecia Rzeczpospolita");
    }

    #[test]
    fn masculine_nouns() {
        assert_eq!(expand("zdobył II Korpus"), "zdobył drugi Korpus");
        assert_eq!(expand("inicjatorem I rozbioru"), "inicjatorem pierwszego rozbioru");
    }

    #[test]
    fn regnal_numbers_follow_the_name() {
        assert_eq!(expand("Mieszko I"), "Mieszko pierwszy");
        assert_eq!(expand("Henryk VIII"), "Henryk ósmy");
        assert_eq!(expand("Ludwik XVI"), "Ludwik szesnasty");
        assert_eq!(expand("Jana III Sobieskiego"), "Jana trzeciego Sobieskiego");
        assert_eq!(expand("wojska Mieszka I wygrały"), "wojska Mieszka pierwszego wygrały");
        assert_eq!(expand("z Napoleonem I"), "z Napoleonem pierwszym");
        assert_eq!(expand("Elżbiety II"), "Elżbiety drugiej");
        assert_eq!(expand("Katarzynie II Wielkiej"), "Katarzynie drugiej Wielkiej");
        assert_eq!(expand("Elżbieta I"), "Elżbieta pierwsza");
    }

    #[test]
    fn punctuation_is_kept() {
        assert_eq!(expand("Kto rządził w XVI wieku?"), "Kto rządził w szesnastym wieku?");
        assert_eq!(expand("Henryk IV, król"), "Henryk czwarty, król");
    }

    #[test]
    fn letters_stay_letters() {
        assert_eq!(expand("witaminy D"), "witaminy D");
        assert_eq!(expand("promienie X"), "promienie X");
        assert_eq!(expand("dźwięk C obniżony"), "dźwięk C obniżony");
        assert_eq!(expand("Jana D"), "Jana D");
        assert_eq!(expand("jako DC"), "jako DC");
        assert_eq!(expand("Ile to dwa i dwa?"), "Ile to dwa i dwa?");
    }
}
