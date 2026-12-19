use std::any::TypeId;
use std::collections::BTreeMap;
use std::fmt::Write;

use ts_rs::{Config, TS, TypeVisitor};

use crate::{auth, budget, transactions, wire};
use gripsou_core::repo::prefs;

pub const PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../frontend/src/api/wire.ts"
);

pub(crate) fn config() -> Config {
    Config::new().with_large_int("number")
}

pub fn render() -> String {
    let mut types = Types {
        cfg: config(),
        decls: BTreeMap::new(),
    };
    types.roots();

    let mut out = String::new();
    for (_, decl) in types.decls.values() {
        out.push_str(decl);
        out.push_str("\n\n");
    }
    out.push_str(&constants());
    out
}

pub(crate) struct Types {
    cfg: Config,
    decls: BTreeMap<String, (TypeId, String)>,
}

impl Types {
    fn roots(&mut self) {
        crate::api_routes().visit_types(self);
    }
}

impl TypeVisitor for Types {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if T::output_path().is_none() {
            T::visit_generics(self);
            return;
        }
        let name = T::ident(&self.cfg);
        let id = TypeId::of::<T>();
        if let Some((seen, _)) = self.decls.get(&name) {
            assert!(
                *seen == id,
                "two wire types are named {name}: rename one with #[ts(rename)]"
            );
            return;
        }
        let decl = format!("export {}", T::decl(&self.cfg));
        self.decls.insert(name, (id, decl));
        T::visit_dependencies(self);
    }
}

fn constants() -> String {
    let ranges: Vec<String> = wire::Range::ALL
        .iter()
        .map(|r| serde_json::to_string(r).expect("a range serializes"))
        .collect();
    let prefs =
        serde_json::to_string_pretty(&prefs::UserPrefs::default()).expect("preferences serialize");
    let mut out = String::new();
    let mut line = |name: &str, value: &dyn std::fmt::Display| {
        writeln!(out, "export const {name} = {value};").expect("a String takes writes");
    };
    line("PASSWORD_MIN_CHARS", &auth::password::MIN_CHARS);
    line("PASSWORD_MAX_CHARS", &auth::password::MAX_CHARS);
    line("PASSKEY_NAME_MAX_CHARS", &auth::passkey::MAX_NAME_CHARS);
    line(
        "LOT_DECIMAL_PLACES",
        &gripsou_core::repo::lot::LOT_DECIMAL_PLACES,
    );
    line(
        "LOT_MAX_INTEGER_DIGITS",
        &gripsou_core::repo::lot::LOT_MAX_INTEGER_DIGITS,
    );
    line("TOTP_DIGITS", &auth::factors::TOTP_DIGITS);
    line(
        "BUDGET_AI_THRESHOLD_MIN",
        prefs::BUDGET_AI_THRESHOLD_RANGE.start(),
    );
    line(
        "BUDGET_AI_THRESHOLD_MAX",
        prefs::BUDGET_AI_THRESHOLD_RANGE.end(),
    );
    line("TRANSACTIONS_LIMIT_DEFAULT", &transactions::LIMIT_DEFAULT);
    line("TRANSACTIONS_LIMIT_MAX", &transactions::LIMIT_MAX);
    line("TREND_MONTHS_DEFAULT", &budget::TREND_DEFAULT_MONTHS);
    line("TREND_MONTHS_MAX", &budget::MAX_TREND_MONTHS);
    line(
        "RANGES",
        &format!(
            "[{}] as const satisfies readonly Range[]",
            ranges.join(", ")
        ),
    );
    line(
        "DEFAULT_RANGE",
        &format!(
            "{} satisfies Range",
            serde_json::to_string(&wire::Range::default()).expect("a range serializes")
        ),
    );
    let buckets: Vec<String> = gripsou_core::repo::budget::transactions::TypeBucket::ALL
        .iter()
        .map(|b| format!("{:?}", b.as_str()))
        .collect();
    line(
        "TYPE_BUCKETS",
        &format!(
            "[{}] as const satisfies readonly TypeBucket[]",
            buckets.join(", ")
        ),
    );
    let sectors: Vec<String> = gripsou_core::dto::Sector::ALL
        .iter()
        .map(|s| format!("{:?}", s.as_str()))
        .collect();
    line(
        "SECTORS",
        &format!(
            "[{}] as const satisfies readonly Sector[]",
            sectors.join(", ")
        ),
    );
    let days_back: Vec<String> = wire::Range::ALL
        .iter()
        .map(|r| {
            let key = serde_json::to_string(r).expect("a range serializes");
            let days = r.days_back().map_or("null".to_string(), |d| d.to_string());
            format!("{key}: {days}")
        })
        .collect();
    line(
        "RANGE_DAYS_BACK",
        &format!(
            "{{ {} }} as const satisfies Record<Range, number | null>",
            days_back.join(", ")
        ),
    );
    writeln!(out, "export const DEFAULT_PREFS: UserPrefs = {prefs};")
        .expect("a String takes writes");
    out
}
