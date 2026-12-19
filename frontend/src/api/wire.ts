export type AcceptReviewResponse = { sameDescriptionCount: number, };

export type Account = { id: string, connectionId: string, name: string, color: string, typeKey: string, value: string, currency: string, valueNative: string | null, fxMissing: boolean, lastSyncAt: number | null, sourceName: string, sourceLogo: string | null, };

export type AccountSeries = { accounts: Array<SeriesAccount>, points: Array<SeriesPoint>, };

export type AiLastRun = { outcome: AiRunOutcome, error: string | null, startedAt: string, };

export type AiRunOutcome = "running" | "ok" | "partial" | "error";

export type AiStatus = { configured: boolean, running: boolean, remaining: number, reviewCount: number, lastRun: AiLastRun | null, };

export type ApplyToDescriptionBody = { categoryId?: string | null, confirmBreakPairs?: boolean, scope?: SameDescriptionScope, };

export type BasisFigures = { meanPrice: string, invested: string, realised: string, unrealised: string | null, };

export type BasisPreview = { reporting: BasisFigures | null, meanPrice: string, invested: string, realised: string, unrealised: string | null, };

export type BreakdownRow = { slice: Slice, amount: string, txnCount: number, avg12?: string, };

export type BudgetAiModelUsage = { model: string, runs: number, runsWithoutUsage: number, tokensIn: number, tokensOut: number, priceIn: string | null, priceOut: string | null, cost: string | null, };

export type BudgetAiPriceReq = { in: string, out: string, };

export type BudgetAiSettings = { provider: string | null, model: string | null, defaultModel: string | null, };

export type BudgetAiUsage = { currency: string, models: Array<BudgetAiModelUsage>, totalCost: string, };

export type BudgetCategory = { id: string, name: string, defaultKey: string | null, color: string, icon: string | null, hint: string | null, kind: CategoryKind, systemKey: string | null, archived: boolean, txCount: number, };

export type BudgetSummary = { txnCount: number, fxMissing: boolean, figures: Figures, sankey: Sankey, breakdown: Array<BreakdownRow>, };

export type BudgetTag = { id: string, name: string, color: string | null, txCount: number, };

export type BudgetTrend = { months: Array<string>, series: Array<TrendSeries>, };

export type BulkBody = { ids?: Array<string> | null, filter?: TransactionParams | null, categoryId?: string | null, addTagIds?: Array<string> | null, checked?: boolean | null, confirmBreakPairs?: boolean, };

export type CategoryBody = { name: string, color: string, icon: string | null, hint: string | null, kind: CategoryKind, archived?: boolean, };

export type CategoryKind = "expense" | "income" | "neutral";

export type CategoryRef = { id: string, name: string, defaultKey: string | null, color: string, icon: string | null, };

export type CategorySource = "user" | "pair" | "ai";

export type ChangePasswordReq = { currentPassword: string, newPassword: string, };

export type CompleteConnectionReq = { connectionId: string, params: { [key in string]: string }, };

export type Composition = { countries: Array<CountryWeight>, sectors: Array<SectorWeight>, };

export type ConnectionState = { id: string, status: ConnectionStatus, lastSyncAt: number | null, lastError: string | null, };

export type ConnectionStatus = "pending" | "ok" | "syncing" | "error" | "awaiting";

export type CountryWeight = { country: string, weight: number, };

export type DeleteAccountReq = { password: string, };

export type DeleteUserReq = { email: string, };

export type EnabledProvider = { key: string, displayName: string, description: string, };

export type FactorSetupReq = { reauth?: string, };

export type Figure = { amount: string, prevMonth?: string, avg12?: string, };

export type Figures = { income: Figure, expenses: Figure, net: Figure, };

export type Health = { status: string, version: string, };

export type Holding = { id: string, ticker: string, name: string, kind: string, logo: string | null, accountId: string, accountName: string, accountColor: string, accountType: string, qty: string, price: string, currency: string, priceCurrency: string, accountCurrency: string, invested: string, investedNative: string, value: string, valueNative: string | null, gl: string, glPct: string, fxMissing: boolean, spark: Array<string> | null, composition: Composition | null, unexplainedQty: string, meanPrice: string, };

export type InitConnectionReq = { providerKey: string, };

export type InitConnectionResp = { connectionId: string, redirectUrl: string | null, };

export type InvestmentReturns = { today: string, total: ReturnFigures, accounts: Array<ReturnAccount>, };

export type InviteLinkResp = { token: string, };

export type LoginOutcome = SessionResponse | MfaRequired;

export type LoginReq = { email: string, password: string, remember?: boolean, };

export type LoginVerifyReq = { challenge: string, totp?: string | null, recoveryCode?: string | null, };

export type Lot = { id: string, t: number, side: LotSide, qty: string, price: string, fee: string, manual: boolean, };

export type LotEntry = { type: LotSide, date: string, quantity: string, unitPrice: string, fee?: string | null, };

export type LotSide = "buy" | "sell";

export type LotSuggestion = { type: LotSide, date: string, quantity: string, unitPrice: string, fee: string, };

export type ManageResp = { redirectUrl: string | null, };

export type MfaRequired = { mfaRequired: true, challenge: string, };

export type MfaStatus = { totp: boolean, recoveryRemaining: number, passkeys: Array<Passkey>, };

export type MissingHolding = { id: string, name: string, };

export type NetWorthPoint = { t: number, netWorth: string | null, invested: string | null, };

export type NetWorthResponse = { points: Array<NetWorthPoint>, summary: NetWorthSummary, };

export type NetWorthSummary = { netWorth: string, invested: string, gainAbs: string, gainPct: string, fxMissing: boolean, };

export type Passkey = { id: string, name: string, createdAt: number, lastUsedAt: number | null, };

export type PasskeyOptions = { challenge: string, options: unknown, };

export type PasskeyRegisterReq = { reauth?: string, challenge: string, credential: unknown, };

export type PasskeySignInReq = { challenge: string, credential: unknown, remember?: boolean, };

export type PatchResult = { sameDescriptionCount?: number, pendingPairBreaks?: number, };

export type PreviewLotsReq = { rows: Array<LotEntry>, };

export type PricePoint = { t: number, price: string, accountPrice: string | null, reportingPrice: string | null, qty: string | null, invested: string | null, reportingInvested: string | null, };

export type Provider = { key: string, kind: ProviderKind, displayName: string, description: string, enabled: boolean, ready: boolean, inUse: boolean, returnAddress: string | null, fields: Array<ProviderField>, };

export type ProviderField = { key: string, label: string, required: boolean, secret: false, value: string | null, } | { key: string, label: string, required: boolean, secret: true, set: boolean, };

export type ProviderGroup = { providerKey: string, providerName: string, connections: Array<SyncConnection>, };

export type ProviderKind = "bank" | "prices" | "composition" | "logos" | "categorize";

export type Range = "7d" | "1mo" | "6mo" | "1y" | "ytd" | "max";

export type RangeParams = { range?: Range, };

export type ReauthReq = { password: string, };

export type ReauthResponse = { reauth: string, };

export type ReauthTokenReq = { reauth: string, };

export type RecoveryCodes = { recoveryCodes: Array<string>, };

export type RedeemInviteReq = { email: string, name: string, password: string, };

export type RedeemResetReq = { password: string, };

export type RenamePasskeyReq = { name: string, };

export type ReorderBody = { ids: Array<string>, };

export type ReturnAccount = { id: string, name: string, color: string, source: string, missing: Array<MissingHolding>, annualised: string | null, since: string | null, invested: string | null, received: string | null, value: string, gain: string | null, gainPct: string | null, excludedHistory: number, excludedRate: number, };

export type ReturnFigures = { annualised: string | null, since: string | null, invested: string | null, received: string | null, value: string, gain: string | null, gainPct: string | null, excludedHistory: number, excludedRate: number, };

export type Role = "admin" | "user";

export type RowSource = "cash" | "lot";

export type SameDescriptionScope = "all" | "review";

export type Sankey = { sources: Array<SliceAmount>, destinations: Array<SliceAmount>, notSpent?: string, drawnFromSavings?: string, };

export type SaveLotsReq = { adds?: Array<LotEntry>, deletes?: Array<string>, };

export type Sector = "communication_services" | "consumer_discretionary" | "consumer_staples" | "energy" | "financials" | "health_care" | "industrials" | "information_technology" | "materials" | "real_estate" | "utilities";

export type SectorWeight = { sector: Sector, weight: number, };

export type SeriesAccount = { id: string, name: string, color: string, };

export type SeriesPoint = { t: number, values: { [key in string]: string | null }, };

export type Session = { id: string, device: string, ip: string | null, createdAt: number, lastActiveAt: number, remembered: boolean, current: boolean, };

export type SessionResponse = { token: string, user: SessionUser, };

export type SessionUser = { id: string, name: string, email: string, role: Role, prefs: UserPrefs, welcomeDone: boolean, };

export type SetBudgetAiSettingsReq = { model?: string | null, };

export type SetProviderFieldReq = { field: string, value?: string | null, };

export type SetProviderReq = { enabled: boolean, };

export type SetRoleReq = { role: Role, };

export type SetupReq = { code: string, email: string, name: string, password: string, };

export type SetupStatus = { needed: boolean, };

export type Slice = { "kind": "category", category: CategoryRef, } | { "kind": "uncategorised" } | { "kind": "other" };

export type SliceAmount = { slice: Slice, amount: string, };

export type SummaryParams = { month?: string | null, from?: string | null, to?: string | null, };

export type SyncAccount = { health: SyncHealth | null, id: string, name: string, color: string, typeKey: string, value: string | null, lastSyncAt: number | null, };

export type SyncAllResp = { started: number, };

export type SyncConnection = { canManage: boolean, providerOn: boolean, health: SyncHealth | null, id: string, displayName: string, status: ConnectionStatus, lastSyncAt: number | null, lastError: string | null, accounts: Array<SyncAccount>, logo: string | null, };

export type SyncHealth = { verified: boolean, lastUpdatedOn: string | null, state: string | null, errorMessage: string | null, nextRetryOn: string | null, };

export type TagBody = { name: string, color: string | null, };

export type TokenInfo = { type: TokenKind, email: string | null, };

export type TokenKind = "invite" | "reset";

export type TotpConfirmReq = { code: string, };

export type TotpSetup = { secret: string, qrSvg: string, };

export type Transaction = { id: string, t: number, type: string, description: string | null, amount: string, amountReporting: string | null, currency: string, accountId: string, accountName: string, accountColor: string, source: RowSource, ticker: string | null, logo: string | null, quantity: string | null, unitPrice: string | null, fee: string | null, categoryId: string | null, categoryName: string | null, categoryDefaultKey: string | null, categoryColor: string | null, categoryIcon: string | null, categoryKind: CategoryKind | null, categorySource: CategorySource | null, categoryConfidence: string | null, needsReview: boolean, checked: boolean, isTransfer: boolean, isOrphanTransfer: boolean, tags: Array<TransactionTag>, };

export type TransactionCounts = { matching: number, total: number, uncategorized: number, selectable: number, matchingTotal: string, fxMissing: boolean, };

export type TransactionParams = { search?: string, accountId?: string, bucket?: TypeBucket, from?: string, to?: string, categoryIds?: string, tagIds?: string, uncategorized?: boolean, needsReview?: boolean, includeTransfers?: boolean, limit?: number, offset?: number, };

export type TransactionPatch = { categoryId?: string | null, tagIds?: Array<string> | null, checked?: boolean | null, confirmBreakPairs?: boolean, offerScope?: SameDescriptionScope, };

export type TransactionTag = { id: string, name: string, color: string | null, };

export type TrendParams = { anchor: string, months?: number | null, };

export type TrendSeries = { slice: Slice, values: Array<string>, };

export type TypeBucket = "all" | "in" | "out" | "lots";

export type UndoReviewReq = { categoryId?: string | null, confidence?: string | null, };

export type UpdateAccountReq = { name: string, typeKey: string, color: string, };

export type UpdatePrefsReq = { [K in keyof UserPrefs]?: UserPrefs[K] | null };

export type UpdateProfileReq = { name: string, email: string, };

export type UpdatedAccount = { id: string, name: string, color: string, typeKey: string, };

export type User = { id: string, name: string, email: string, role: Role, joinedAt: number, isSelf: boolean, avatar: string | null, };

export type UserPrefs = { currency: string, timeZone: string, budgetAiEnabled: boolean, budgetAiThreshold: number, uiLanguage: string, dateFormat: string, numberGroupSep: string, numberDecimalSep: string, numberDecimals: number, currencyPosition: string, percentDecimals: number, privateMode: boolean, showChecked: boolean, avatar?: string, };

export type WriteResult = { updated: number, pendingPairBreaks?: number, ids?: Array<string>, };

export const PASSWORD_MIN_CHARS = 8;
export const PASSWORD_MAX_CHARS = 128;
export const PASSKEY_NAME_MAX_CHARS = 64;
export const LOT_DECIMAL_PLACES = 8;
export const LOT_MAX_INTEGER_DIGITS = 12;
export const TOTP_DIGITS = 6;
export const BUDGET_AI_THRESHOLD_MIN = 50;
export const BUDGET_AI_THRESHOLD_MAX = 95;
export const TRANSACTIONS_LIMIT_DEFAULT = 200;
export const TRANSACTIONS_LIMIT_MAX = 500;
export const TREND_MONTHS_DEFAULT = 12;
export const TREND_MONTHS_MAX = 24;
export const RANGES = ["7d", "1mo", "6mo", "1y", "ytd", "max"] as const satisfies readonly Range[];
export const DEFAULT_RANGE = "6mo" satisfies Range;
export const TYPE_BUCKETS = ["all", "in", "out", "lots"] as const satisfies readonly TypeBucket[];
export const SECTORS = ["communication_services", "consumer_discretionary", "consumer_staples", "energy", "financials", "health_care", "industrials", "information_technology", "materials", "real_estate", "utilities"] as const satisfies readonly Sector[];
export const RANGE_DAYS_BACK = { "7d": 7, "1mo": 30, "6mo": 182, "1y": 365, "ytd": null, "max": 4000 } as const satisfies Record<Range, number | null>;
export const DEFAULT_PREFS: UserPrefs = {
  "uiLanguage": "en",
  "dateFormat": "DD/MM/YYYY",
  "numberGroupSep": " ",
  "numberDecimalSep": ",",
  "numberDecimals": 2,
  "currencyPosition": "after",
  "percentDecimals": 2,
  "privateMode": false,
  "showChecked": false,
  "currency": "EUR",
  "timeZone": "Europe/Paris",
  "budgetAiEnabled": false,
  "budgetAiThreshold": 70
};
