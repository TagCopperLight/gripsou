use crate::text_enum::text_enum;

text_enum! {
    pub enum CategoryKind {
        Expense = "expense",
        Income = "income",
        Neutral = "neutral",
    }
}

text_enum! {
    pub enum CategorySource {
        User = "user",
        Pair = "pair",
        Ai = "ai",
    }
}

text_enum! {
    pub enum SeedKey {
        OtherExpense = "other_expense",
    }
}

text_enum! {
    pub enum SystemKey {
        InternalTransfer = "internal_transfer",
    }
}

text_enum! {
    pub enum AiRunOutcome {
        Running = "running",
        Ok = "ok",
        Partial = "partial",
        Error = "error",
    }
}

text_enum! {
    pub enum RowSource {
        Cash = "cash",
        Lot = "lot",
    }
}
