use crate::{Result, git::Review};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

pub fn render(review: &Review) -> Result<String> {
    // JSON strings may contain HTML end tags. Escaping '<' prevents repository
    // content from terminating the inert JSON script element.
    let data = serde_json::to_string(review)?
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    Ok(include_str!("../ui/report.html")
        .replace("/* REVIEW_DESK_CSS */", include_str!("../ui/report.css"))
        .replace("/* REVIEW_DESK_JS */", include_str!("../ui/report.js"))
        .replace("REVIEW_DESK_DATA", &data))
}

pub fn write(review: &Review, destination: &Path) -> Result<()> {
    let html = render(review)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    file.write_all(html.as_bytes())?;
    file.sync_all()?;
    Ok(())
}
