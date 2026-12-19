use chrono::NaiveDate;
use gripsou_core::budget::ai::{candidates_for, decide};
use gripsou_core::budget::vocab::CategoryKind;
use gripsou_core::categorize::{CategorizeItem, CategoryOption, Guess};
use rust_decimal::Decimal;
use uuid::Uuid;

fn cat(kind: CategoryKind) -> CategoryOption {
    CategoryOption {
        id: Uuid::new_v4(),
        name: kind.to_string(),
        kind,
        hint: None,
    }
}

fn item(candidates: Vec<Uuid>) -> CategorizeItem {
    CategorizeItem {
        key: Uuid::new_v4(),
        description: "LECLERC".into(),
        amount: Decimal::new(-1200, 2),
        currency: "EUR".into(),
        account_type: "checking".into(),
        date: NaiveDate::from_ymd_opt(2026, 9, 1).unwrap(),
        candidates,
        examples: vec![],
    }
}

fn guess(key: Uuid, cat: Option<Uuid>, conf: Option<Decimal>) -> Guess {
    Guess {
        key,
        category_id: cat,
        confidence: conf,
    }
}

#[test]
fn money_out_sees_expense_and_neutral() {
    let cats = [
        cat(CategoryKind::Expense),
        cat(CategoryKind::Income),
        cat(CategoryKind::Neutral),
    ];
    let ids = candidates_for(Decimal::new(-500, 2), &cats);
    assert_eq!(ids, vec![cats[0].id, cats[2].id]);
}

#[test]
fn money_in_sees_income_and_neutral() {
    let cats = [
        cat(CategoryKind::Expense),
        cat(CategoryKind::Income),
        cat(CategoryKind::Neutral),
    ];
    let ids = candidates_for(Decimal::new(500, 2), &cats);
    assert_eq!(ids, vec![cats[1].id, cats[2].id]);
}

#[test]
fn zero_amount_has_no_candidates() {
    let cats = [cat(CategoryKind::Expense), cat(CategoryKind::Income)];
    assert!(candidates_for(Decimal::ZERO, &cats).is_empty());
}

#[test]
fn a_valid_guess_passes_through() {
    let c = Uuid::new_v4();
    let it = item(vec![c]);
    let d = decide(
        std::slice::from_ref(&it),
        vec![guess(it.key, Some(c), Some(Decimal::new(82, 2)))],
    );
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].txn_id, it.key);
    assert_eq!(d[0].category_id, Some(c));
    assert_eq!(d[0].confidence, Some(Decimal::new(82, 2)));
}

#[test]
fn an_id_outside_the_candidates_is_an_abstention() {
    let it = item(vec![Uuid::new_v4()]);
    let d = decide(
        std::slice::from_ref(&it),
        vec![guess(it.key, Some(Uuid::new_v4()), Some(Decimal::ONE))],
    );
    assert_eq!(d[0].category_id, None);
    assert_eq!(d[0].confidence, None);
}

#[test]
fn an_item_without_a_guess_gets_no_decision() {
    let c = Uuid::new_v4();
    let (a, b) = (item(vec![c]), item(vec![c]));
    let d = decide(&[a.clone(), b], vec![guess(a.key, Some(c), None)]);
    assert_eq!(d.len(), 1, "the unanswered item stays pending");
    assert_eq!(d[0].txn_id, a.key);
}

#[test]
fn a_guess_saying_nothing_fits_is_an_abstention() {
    let it = item(vec![Uuid::new_v4()]);
    let d = decide(std::slice::from_ref(&it), vec![guess(it.key, None, None)]);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].category_id, None);
}

#[test]
fn two_guesses_for_one_item_are_an_abstention() {
    let c = Uuid::new_v4();
    let it = item(vec![c]);
    let d = decide(
        std::slice::from_ref(&it),
        vec![guess(it.key, Some(c), None), guess(it.key, Some(c), None)],
    );
    assert_eq!(d[0].category_id, None);
}

#[test]
fn a_guess_for_an_unknown_key_is_ignored() {
    let c = Uuid::new_v4();
    let it = item(vec![c]);
    let d = decide(
        std::slice::from_ref(&it),
        vec![
            guess(Uuid::new_v4(), Some(c), None),
            guess(it.key, Some(c), None),
        ],
    );
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].category_id, Some(c));
}

#[test]
fn confidence_is_clamped_to_the_unit_interval() {
    let c = Uuid::new_v4();
    let (a, b) = (item(vec![c]), item(vec![c]));
    let d = decide(
        &[a.clone(), b.clone()],
        vec![
            guess(a.key, Some(c), Some(Decimal::new(17, 1))),
            guess(b.key, Some(c), Some(Decimal::new(-2, 1))),
        ],
    );
    assert_eq!(d[0].confidence, Some(Decimal::ONE));
    assert_eq!(d[1].confidence, Some(Decimal::ZERO));
}
