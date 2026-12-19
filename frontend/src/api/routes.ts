import type {
  AcceptReviewResponse,
  Account,
  AccountSeries,
  AiStatus,
  ApplyToDescriptionBody,
  BasisPreview,
  BudgetAiPriceReq,
  BudgetAiSettings,
  BudgetAiUsage,
  BudgetCategory,
  BudgetSummary,
  BudgetTag,
  BudgetTrend,
  BulkBody,
  CategoryBody,
  ChangePasswordReq,
  CompleteConnectionReq,
  ConnectionState,
  DeleteAccountReq,
  DeleteUserReq,
  EnabledProvider,
  FactorSetupReq,
  Health,
  Holding,
  InitConnectionReq,
  InitConnectionResp,
  InvestmentReturns,
  InviteLinkResp,
  LoginOutcome,
  LoginReq,
  LoginVerifyReq,
  Lot,
  LotSuggestion,
  ManageResp,
  MfaStatus,
  NetWorthResponse,
  Passkey,
  PasskeyOptions,
  PasskeyRegisterReq,
  PasskeySignInReq,
  PatchResult,
  PreviewLotsReq,
  PricePoint,
  Provider,
  ProviderGroup,
  RangeParams,
  ReauthReq,
  ReauthResponse,
  ReauthTokenReq,
  RecoveryCodes,
  RedeemInviteReq,
  RedeemResetReq,
  RenamePasskeyReq,
  ReorderBody,
  SaveLotsReq,
  Session,
  SessionResponse,
  SessionUser,
  SetBudgetAiSettingsReq,
  SetProviderFieldReq,
  SetProviderReq,
  SetRoleReq,
  SetupReq,
  SetupStatus,
  SummaryParams,
  SyncAllResp,
  TagBody,
  TokenInfo,
  TotpConfirmReq,
  TotpSetup,
  Transaction,
  TransactionCounts,
  TransactionParams,
  TransactionPatch,
  TrendParams,
  UndoReviewReq,
  UpdateAccountReq,
  UpdatePrefsReq,
  UpdateProfileReq,
  UpdatedAccount,
  User,
  WriteResult,
} from "./wire";

export const ROUTES = [
  "GET /account-types",
  "GET /accounts",
  "PATCH /accounts/:id",
  "GET /accounts/series",
  "DELETE /auth/account",
  "POST /auth/change-password",
  "POST /auth/invite/:token/redeem",
  "POST /auth/login",
  "POST /auth/login/verify",
  "POST /auth/logout",
  "GET /auth/me",
  "PATCH /auth/me",
  "DELETE /auth/mfa/passkeys/:id",
  "PATCH /auth/mfa/passkeys/:id",
  "POST /auth/mfa/passkeys/register",
  "POST /auth/mfa/passkeys/register/options",
  "POST /auth/mfa/recovery/regenerate",
  "GET /auth/mfa/status",
  "DELETE /auth/mfa/totp",
  "POST /auth/mfa/totp/confirm",
  "POST /auth/mfa/totp/setup",
  "POST /auth/passkey",
  "POST /auth/passkey/options",
  "PATCH /auth/prefs",
  "POST /auth/reauth",
  "POST /auth/reset/:token/redeem",
  "DELETE /auth/sessions",
  "GET /auth/sessions",
  "DELETE /auth/sessions/:id",
  "GET /auth/token/:token",
  "POST /auth/welcome",
  "GET /budget/categories",
  "POST /budget/categories",
  "DELETE /budget/categories/:id",
  "PATCH /budget/categories/:id",
  "PUT /budget/categories/order",
  "POST /budget/categorize",
  "GET /budget/categorize/status",
  "POST /budget/review/:id/accept",
  "POST /budget/review/:id/undo",
  "GET /budget/summary",
  "GET /budget/tags",
  "POST /budget/tags",
  "DELETE /budget/tags/:id",
  "PATCH /budget/tags/:id",
  "GET /budget/trend",
  "GET /connections",
  "DELETE /connections/:id",
  "POST /connections/:id/manage",
  "POST /connections/:id/sync",
  "POST /connections/complete",
  "POST /connections/init",
  "GET /dashboard/net-worth",
  "GET /health",
  "GET /holdings",
  "GET /holdings/:id/lots",
  "PUT /holdings/:id/lots",
  "POST /holdings/:id/lots/preview",
  "GET /holdings/:id/lots/suggestions",
  "GET /holdings/:id/prices",
  "GET /investments/returns",
  "POST /invites",
  "GET /providers",
  "PATCH /providers/:key",
  "PATCH /providers/:key/fields",
  "GET /providers/enabled",
  "GET /settings/budget-ai",
  "PATCH /settings/budget-ai",
  "GET /settings/budget-ai/models/:provider",
  "PUT /settings/budget-ai/prices",
  "GET /settings/budget-ai/usage",
  "GET /setup",
  "POST /setup",
  "POST /sync",
  "GET /transactions",
  "PATCH /transactions/:id",
  "POST /transactions/:id/apply-to-description",
  "POST /transactions/bulk",
  "GET /transactions/counts",
  "GET /users",
  "DELETE /users/:id",
  "PATCH /users/:id",
  "POST /users/:id/reset-link",
  "POST /webhooks/:provider",
] as const;

export type Route = (typeof ROUTES)[number];

export type Api = {
  "GET /account-types": { res: Array<string> };
  "GET /accounts": { res: Array<Account> };
  "PATCH /accounts/:id": { body: UpdateAccountReq; res: UpdatedAccount };
  "GET /accounts/series": { query: RangeParams; res: AccountSeries };
  "DELETE /auth/account": { body: DeleteAccountReq; res: void };
  "POST /auth/change-password": { body: ChangePasswordReq; res: void };
  "POST /auth/invite/:token/redeem": { body: RedeemInviteReq; res: SessionResponse };
  "POST /auth/login": { body: LoginReq; res: LoginOutcome };
  "POST /auth/login/verify": { body: LoginVerifyReq; res: SessionResponse };
  "POST /auth/logout": { res: void };
  "GET /auth/me": { res: SessionUser };
  "PATCH /auth/me": { body: UpdateProfileReq; res: SessionUser };
  "DELETE /auth/mfa/passkeys/:id": { res: void };
  "PATCH /auth/mfa/passkeys/:id": { body: RenamePasskeyReq; res: void };
  "POST /auth/mfa/passkeys/register": { body: PasskeyRegisterReq; res: Passkey };
  "POST /auth/mfa/passkeys/register/options": { body: FactorSetupReq; res: PasskeyOptions };
  "POST /auth/mfa/recovery/regenerate": { body: ReauthTokenReq; res: RecoveryCodes };
  "GET /auth/mfa/status": { res: MfaStatus };
  "DELETE /auth/mfa/totp": { body: ReauthTokenReq; res: void };
  "POST /auth/mfa/totp/confirm": { body: TotpConfirmReq; res: RecoveryCodes };
  "POST /auth/mfa/totp/setup": { body: FactorSetupReq; res: TotpSetup };
  "POST /auth/passkey": { body: PasskeySignInReq; res: SessionResponse };
  "POST /auth/passkey/options": { res: PasskeyOptions };
  "PATCH /auth/prefs": { body: UpdatePrefsReq; res: SessionUser };
  "POST /auth/reauth": { body: ReauthReq; res: ReauthResponse };
  "POST /auth/reset/:token/redeem": { body: RedeemResetReq; res: SessionResponse };
  "DELETE /auth/sessions": { res: void };
  "GET /auth/sessions": { res: Array<Session> };
  "DELETE /auth/sessions/:id": { res: void };
  "GET /auth/token/:token": { res: TokenInfo };
  "POST /auth/welcome": { res: void };
  "GET /budget/categories": { res: Array<BudgetCategory> };
  "POST /budget/categories": { body: CategoryBody; res: BudgetCategory };
  "DELETE /budget/categories/:id": { res: void };
  "PATCH /budget/categories/:id": { body: CategoryBody; res: BudgetCategory };
  "PUT /budget/categories/order": { body: ReorderBody; res: void };
  "POST /budget/categorize": { res: void };
  "GET /budget/categorize/status": { res: AiStatus };
  "POST /budget/review/:id/accept": { res: AcceptReviewResponse };
  "POST /budget/review/:id/undo": { body: UndoReviewReq; res: void };
  "GET /budget/summary": { query: SummaryParams; res: BudgetSummary };
  "GET /budget/tags": { res: Array<BudgetTag> };
  "POST /budget/tags": { body: TagBody; res: BudgetTag };
  "DELETE /budget/tags/:id": { res: void };
  "PATCH /budget/tags/:id": { body: TagBody; res: BudgetTag };
  "GET /budget/trend": { query: TrendParams; res: BudgetTrend };
  "GET /connections": { res: Array<ProviderGroup> };
  "DELETE /connections/:id": { res: void };
  "POST /connections/:id/manage": { res: ManageResp };
  "POST /connections/:id/sync": { res: ConnectionState };
  "POST /connections/complete": { body: CompleteConnectionReq; res: void };
  "POST /connections/init": { body: InitConnectionReq; res: InitConnectionResp };
  "GET /dashboard/net-worth": { query: RangeParams; res: NetWorthResponse };
  "GET /health": { res: Health };
  "GET /holdings": { res: Array<Holding> };
  "GET /holdings/:id/lots": { res: Array<Lot> };
  "PUT /holdings/:id/lots": { body: SaveLotsReq; res: void };
  "POST /holdings/:id/lots/preview": { body: PreviewLotsReq; res: BasisPreview };
  "GET /holdings/:id/lots/suggestions": { res: Array<LotSuggestion> };
  "GET /holdings/:id/prices": { query: RangeParams; res: Array<PricePoint> };
  "GET /investments/returns": { res: InvestmentReturns };
  "POST /invites": { res: InviteLinkResp };
  "GET /providers": { res: Array<Provider> };
  "PATCH /providers/:key": { body: SetProviderReq; res: Array<Provider> };
  "PATCH /providers/:key/fields": { body: SetProviderFieldReq; res: Provider };
  "GET /providers/enabled": { res: Array<EnabledProvider> };
  "GET /settings/budget-ai": { res: BudgetAiSettings };
  "PATCH /settings/budget-ai": { body: SetBudgetAiSettingsReq; res: void };
  "GET /settings/budget-ai/models/:provider": { res: Array<string> };
  "PUT /settings/budget-ai/prices": { body: { [key in string]: BudgetAiPriceReq }; res: void };
  "GET /settings/budget-ai/usage": { res: BudgetAiUsage };
  "GET /setup": { res: SetupStatus };
  "POST /setup": { body: SetupReq; res: SessionResponse };
  "POST /sync": { res: SyncAllResp };
  "GET /transactions": { query: TransactionParams; res: Array<Transaction> };
  "PATCH /transactions/:id": { body: TransactionPatch; res: PatchResult };
  "POST /transactions/:id/apply-to-description": { body: ApplyToDescriptionBody; res: WriteResult };
  "POST /transactions/bulk": { body: BulkBody; res: WriteResult };
  "GET /transactions/counts": { query: TransactionParams; res: TransactionCounts };
  "GET /users": { res: Array<User> };
  "DELETE /users/:id": { body: DeleteUserReq; res: void };
  "PATCH /users/:id": { body: SetRoleReq; res: void };
  "POST /users/:id/reset-link": { body: ReauthTokenReq; res: InviteLinkResp };
  "POST /webhooks/:provider": { body: unknown; res: void };
};
