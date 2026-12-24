//! The error a cell of the file shows. The file has no code for one, only what the cell showed: the name of the error in the
//! language of the program that saved it (`#VALEUR !`, `#WERT!`), or LibreOffice's own number for it (`Err:502`).

use gridcraft_core::CellError;

/// The names of the errors in the languages spreadsheet programs translate them to, without their marks.
const NAMES: [(CellError, &[&str]); 7] = [
    (
        CellError::Null,
        &["NULL", "NUL", "NULO", "NULLO", "NULLA", "LEEG", "ZERO", "ПУСТО", "ТИЛИ", "SKÄRNING", "TYHJÄ", "BOŞ", "ΚΕΝΟ", "PRAZNO", "TUŠČIA"],
    ),
    (
        CellError::Div0,
        &[
            "DIV/0",
            "DEEL/0",
            "DZIEL/0",
            "ДЕЛ/0",
            "ДІЛ/0",
            "DIVISION/0",
            "JAKO/0",
            "SAYI/0",
            "BÖL/0",
            "DĚLENÍ_NULOU",
            "DELENIENULOU",
            "ZÉRÓOSZTÓ",
            "ΔΙΑΙΡ/0",
        ],
    ),
    (
        CellError::Value,
        &[
            "VALUE",
            "VALEUR",
            "WERT",
            "VALOR",
            "VALORE",
            "WAARDE",
            "ARG",
            "ЗНАЧ",
            "ЗНАЧЕН",
            "VÄRDEFEL",
            "VÄRDE",
            "VÆRDI",
            "VERDI",
            "ARVO",
            "HODNOTA",
            "ÉRTÉK",
            "DEĞER",
            "ΤΙΜΗ",
            "VRIJEDNOST",
            "VREDNOST",
            "VALOARE",
        ],
    ),
    (
        CellError::Ref,
        &[
            "REF",
            "BEZUG",
            "RIF",
            "VERW",
            "ADR",
            "ССЫЛКА",
            "ССЫЛ",
            "ПОСИЛ",
            "ПОСИЛАННЯ",
            "REFERENS",
            "REFERENCE",
            "VIITTAUS",
            "VIITE",
            "ODKAZ",
            "HIV",
            "BAŞV",
            "ΑΝΑΦ",
            "SKLIC",
        ],
    ),
    (
        CellError::Name,
        &[
            "NAME",
            "NOM",
            "NOMBRE",
            "NOME",
            "NAAM",
            "NAZWA",
            "ИМЯ",
            "ІМ'Я",
            "NAMN",
            "NAVN",
            "NIMI",
            "NÁZEV",
            "NÁZOV",
            "NÉV",
            "AD",
            "ΟΝΟΜΑ",
            "NAZIV",
            "IME",
            "NUME",
        ],
    ),
    (
        CellError::Num,
        &["NUM", "NOMBRE!", "ZAHL", "NÚM", "GETAL", "LICZBA", "ЧИСЛО", "OGILTIGT", "LUKU", "ČÍSLO", "SZÁM", "SAYI", "ΑΡΙΘ", "BROJ", "ŠTEV"],
    ),
    (
        CellError::NA,
        &[
            "N/A",
            "NA",
            "NV",
            "N/D",
            "ND",
            "N/DISP",
            "N/B",
            "Н/Д",
            "SAKNAS",
            "I/T",
            "IKKETILGÆNGELIG",
            "PUUTTUU",
            "NENÍ_K_DISPOZICI",
            "NEDOSTUPNÝ",
            "HIÁNYZIK",
            "YOK",
            "Δ/Υ",
        ],
    ),
];

/// The error a cell with `shown` in it has; the general one, `#VALUE!`, for a name this list does not know.
pub(super) fn shown(shown: &str) -> CellError {
    let shown = shown.trim();
    if let Some(error) = CellError::parse(shown) {
        return error;
    }
    if let Some(number) = shown.strip_prefix("Err:").or_else(|| shown.strip_prefix("#ERR")) {
        return match number.trim().parse::<u16>().unwrap_or(0) {
            503 | 523 => CellError::Num,
            521 => CellError::Null,
            522 => CellError::Circ,
            524 => CellError::Ref,
            525 => CellError::Name,
            532 => CellError::Div0,
            32767 => CellError::NA,
            _ => CellError::Value,
        };
    }
    // French has one word for two of them: `#NOMBRE !` is a number and `#NOM ?` a name; in Spanish `#¿NOMBRE?` is the name.
    let word: String =
        shown.chars().filter(|c| !matches!(c, '#' | '!' | '?' | '¡' | '¿') && !c.is_whitespace()).flat_map(char::to_uppercase).collect();
    let marked = format!("{word}!");
    let by = |word: &str| NAMES.iter().find(|(_, names)| names.contains(&word)).map(|(error, _)| *error);
    (if shown.ends_with('!') { by(&marked) } else { None }).or_else(|| by(&word)).unwrap_or(CellError::Value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_is_read_in_the_language_it_was_saved_in() {
        for (text, error) in [
            ("#DIV/0!", CellError::Div0),
            ("#DIV/0 !", CellError::Div0),
            ("#¡DIV/0!", CellError::Div0),
            ("#VALEUR\u{a0}!", CellError::Value),
            ("#WERT!", CellError::Value),
            ("#¡VALOR!", CellError::Value),
            ("#BEZUG!", CellError::Ref),
            ("#REF\u{202f}!", CellError::Ref),
            ("#NOM ?", CellError::Name),
            ("#NOMBRE !", CellError::Num),
            ("#¿NOMBRE?", CellError::Name),
            ("#NOMBRE?", CellError::Name),
            ("#ZAHL!", CellError::Num),
            ("#NÚM!", CellError::Num),
            ("#N/D", CellError::NA),
            ("#NV", CellError::NA),
            ("#Н/Д", CellError::NA),
            ("#ЧИСЛО!", CellError::Num),
            ("#NUL !", CellError::Null),
            ("Err:502", CellError::Value),
            ("Err:503", CellError::Num),
            ("Err:522", CellError::Circ),
            ("Err:532", CellError::Div0),
            ("Err:508", CellError::Value),
            ("something else", CellError::Value),
            ("", CellError::Value),
        ] {
            assert_eq!(shown(text), error, "{text}");
        }
    }

    #[test]
    fn no_word_stands_for_two_errors() {
        let mut words: Vec<&str> = NAMES.iter().flat_map(|(_, names)| names.iter().copied()).collect();
        let count = words.len();
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), count);
    }
}
