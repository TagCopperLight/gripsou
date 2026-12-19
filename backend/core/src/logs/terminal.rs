use std::fmt::{self, Write as _};

use tracing::field::Field;
use tracing_subscriber::field::MakeExt;
use tracing_subscriber::fmt::format::{Writer, debug_fn};
use tracing_subscriber::fmt::{FormatFields, MakeWriter};

const SHORT_ID: usize = 8;

pub(super) fn fields() -> impl for<'w> FormatFields<'w> + Send + Sync + 'static {
    debug_fn(write_field).delimited(" ")
}

fn write_field(w: &mut Writer<'_>, field: &Field, value: &dyn fmt::Debug) -> fmt::Result {
    let mut text = String::new();
    write!(text, "{value:?}")?;
    let text = short_uuid(&text);
    if field.name() == "message" {
        return w.write_str(text);
    }
    if w.has_ansi_escapes() {
        write!(w, "\x1b[3m{}\x1b[0m\x1b[2m=\x1b[0m{text}", field.name())
    } else {
        write!(w, "{}={text}", field.name())
    }
}

fn short_uuid(text: &str) -> &str {
    if uuid::Uuid::try_parse(text).is_ok() {
        &text[..SHORT_ID]
    } else {
        text
    }
}

pub(super) fn layer<S, W>(out: W, ansi: bool) -> impl tracing_subscriber::Layer<S>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    tracing_subscriber::fmt::layer()
        .fmt_fields(fields())
        .with_ansi(ansi)
        .with_writer(out)
}
