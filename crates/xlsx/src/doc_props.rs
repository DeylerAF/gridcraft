//! What a file says of its workbook as a document: who made it and saved it, when, and with which program
//! (`docProps/core.xml` and `docProps/app.xml`; ISO/IEC 29500-2 §11 and 29500-1 §15.2.12.3). The properties a person makes up
//! are a part of their own, in [`crate::document_properties`].

use std::fmt::Write as _;

use gridcraft_model::DocProps;

use crate::xml::{El, esc};

const CORE: &str = "<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">";
const APP: &str = "<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">";

/// The program that is named when the file named no other.
const OWN: &str = "GridCraft";

/// The properties that are kept and nothing more: the prefix each has in the file, and its name.
const KEPT_CORE: [(&str, &str); 8] = [
    ("cp", "category"),
    ("cp", "contentStatus"),
    ("cp", "contentType"),
    ("dc", "identifier"),
    ("dc", "language"),
    ("cp", LAST_PRINTED),
    ("cp", "revision"),
    ("cp", "version"),
];
const KEPT_APP: [&str; 2] = ["HyperlinkBase", MANAGER];
const LAST_PRINTED: &str = "lastPrinted";
const MANAGER: &str = "Manager";

/// Reads the two parts into `props`.
pub(crate) fn read(props: &mut DocProps, core: Option<&El>, app: Option<&El>) {
    let text = |part: Option<&El>, name: &str| part.and_then(|part| part.child(name)).map(|e| e.text.clone()).unwrap_or_default();
    for (slot, name) in [
        (&mut props.title, "title"),
        (&mut props.subject, "subject"),
        (&mut props.author, "creator"),
        (&mut props.keywords, "keywords"),
        (&mut props.description, "description"),
        (&mut props.last_saved_by, "lastModifiedBy"),
    ] {
        *slot = text(core, name);
    }
    props.created = moment(&text(core, "created")).unwrap_or_default();
    props.modified = moment(&text(core, "modified")).unwrap_or_default();
    props.company = text(app, "Company");
    let maker = text(app, "Application");
    if maker != OWN {
        props.application = maker;
        props.app_version = text(app, "AppVersion");
    }
    let names = KEPT_CORE.iter().map(|(_, name)| (core, *name)).chain(KEPT_APP.iter().map(|name| (app, *name)));
    for (part, name) in names {
        let value = text(part, name);
        let value = if name == LAST_PRINTED { moment(&value).unwrap_or_default() } else { value };
        if !value.is_empty() {
            props.others.insert(name.to_string(), value);
        }
    }
}

/// The two parts of a workbook with `props`, without their XML declaration. `private` leaves out who made it and who saved it.
pub(crate) fn write(props: &DocProps, private: bool) -> (String, String) {
    let person = |name: &'static str, value: &str| (name, if private { String::new() } else { value.to_string() });
    let mut core = String::from(CORE);
    let mut push = |name: &str, kind: &str, value: &str| {
        if !value.is_empty() {
            let _ = write!(core, "<{name}{kind}>{}</{name}>", esc(value));
        }
    };
    for (name, value) in [
        ("dc:title", props.title.clone()),
        ("dc:subject", props.subject.clone()),
        person("dc:creator", &props.author),
        ("cp:keywords", props.keywords.clone()),
        ("dc:description", props.description.clone()),
        person("cp:lastModifiedBy", &props.last_saved_by),
    ] {
        push(name, "", &value);
    }
    for (name, value) in [("dcterms:created", &props.created), ("dcterms:modified", &props.modified)] {
        push(name, " xsi:type=\"dcterms:W3CDTF\"", value);
    }
    for (prefix, name) in KEPT_CORE {
        if let Some(value) = props.others.get(name) {
            push(&format!("{prefix}:{name}"), "", value);
        }
    }
    core.push_str("</cp:coreProperties>");

    let mut app = String::from(APP);
    let mut push = |name: &str, value: &str| {
        if !value.is_empty() {
            let _ = write!(app, "<{name}>{}</{name}>", esc(value));
        }
    };
    // LibreOffice takes the heights of the rows as they are only from the programs it knows.
    if props.application.is_empty() {
        push("Application", OWN);
    } else {
        push("Application", &props.application);
        push("AppVersion", &props.app_version);
    }
    if !private {
        push("Company", &props.company);
    }
    for name in KEPT_APP.into_iter().filter(|name| !private || *name != MANAGER) {
        if let Some(value) = props.others.get(name) {
            push(name, value);
        }
    }
    app.push_str("</Properties>");
    (core, app)
}

/// `text` as a moment of a file, `2026-12-24T10:00:00Z`, or a day alone; nothing when it is neither. One without a zone is
/// taken as it is said, and the parts of a second are left out: a program can refuse a file for them.
pub(crate) fn moment(text: &str) -> Option<String> {
    let numbers = |text: &str, sep: char, sizes: &[usize]| {
        let parts: Vec<&str> = text.split(sep).collect();
        parts.len() == sizes.len() && parts.iter().zip(sizes).all(|(part, size)| part.len() == *size && part.bytes().all(|b| b.is_ascii_digit()))
    };
    let text = text.trim();
    let (day, time) = text.split_once('T').map_or((text, None), |(day, time)| (day, Some(time)));
    if !numbers(day, '-', &[4, 2, 2]) {
        return None;
    }
    let Some(time) = time else { return Some(day.to_string()) };
    let (time, zone) = match time.find(['Z', '+', '-']) {
        Some(at) => time.split_at_checked(at)?,
        None => (time, "Z"),
    };
    let time = time.split_once('.').map_or(time, |(whole, _)| whole);
    let time = if numbers(time, ':', &[2, 2]) { format!("{time}:00") } else { time.to_string() };
    let known_zone = zone == "Z" || zone.get(1..).is_some_and(|z| numbers(z, ':', &[2, 2]));
    (numbers(&time, ':', &[2, 2, 2]) && known_zone).then(|| format!("{day}T{time}{zone}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_one_a_file_can_say() {
        for (text, said) in [
            ("2026-12-24T10:00:00Z", "2026-12-24T10:00:00Z"),
            (" 2026-12-24T10:00:00+02:00", "2026-12-24T10:00:00+02:00"),
            // As LibreOffice writes them in an OpenDocument file.
            ("2026-12-24T10:00:00.123456789", "2026-12-24T10:00:00Z"),
            ("2026-12-24T10:00", "2026-12-24T10:00:00Z"),
            ("2026-12-24", "2026-12-24"),
        ] {
            assert_eq!(moment(text).as_deref(), Some(said));
        }
        for text in ["", "yesterday", "2026-12", "2026-12-24T", "2026-12-24T10", "2026-12-24T10:00:00Zebra", "2026-12-24T10:00:00+2", "é026-12-24"] {
            assert_eq!(moment(text), None, "{text}");
        }
    }
}
