import {
  createRootRouteWithContext,
  createRoute,
  createRouter,
  lazyRouteComponent,
  redirect,
  Outlet,
} from "@tanstack/react-router";
import { RootLayout } from "./shell/RootLayout";
import { CrashPage } from "./shell/CrashPage";
import { isPhone } from "./ui/usePhone";
import type { AuthValue } from "./auth/context";
import { scrollRestorationOptions } from "./lib/scroll";

const Dashboard = lazyRouteComponent(() => import("./features/dashboard/Dashboard"), "Dashboard");
const Accounts = lazyRouteComponent(() => import("./features/accounts/Accounts"), "Accounts");
const Investments = lazyRouteComponent(() => import("./features/investments/Investments"), "Investments");
const Budget = lazyRouteComponent(() => import("./features/budget/Budget"), "Budget");
const BudgetOverview = lazyRouteComponent(() => import("./features/budget/overview/Overview"), "BudgetOverview");
const TransactionsMode = lazyRouteComponent(() => import("./features/budget/transactions/TransactionsMode"), "TransactionsMode");
const ReviewMode = lazyRouteComponent(() => import("./features/budget/review/ReviewMode"), "ReviewMode");
const Login = lazyRouteComponent(() => import("./features/auth/Login"), "Login");
const SettingsLayout = lazyRouteComponent(() => import("./features/settings/SettingsLayout"), "SettingsLayout");
const SettingsHome = lazyRouteComponent(() => import("./features/settings/SettingsLayout"), "SettingsHome");
const SettingsGeneral = lazyRouteComponent(() => import("./features/settings/general/General"), "SettingsGeneral");
const SettingsAccount = lazyRouteComponent(() => import("./features/settings/account/Account"), "SettingsAccount");
const SettingsConnections = lazyRouteComponent(() => import("./features/connections/Connections"), "SettingsConnections");
const SettingsBudget = lazyRouteComponent(() => import("./features/budget/settings/Budget"), "SettingsBudget");
const SettingsUsers = lazyRouteComponent(() => import("./features/settings/users/Users"), "SettingsUsers");
const SettingsServer = lazyRouteComponent(() => import("./features/settings/server/Server"), "SettingsServer");
const ConnectionCallback = lazyRouteComponent(() => import("./features/connections/ConnectionCallback"), "ConnectionCallback");
const Invite = lazyRouteComponent(() => import("./features/auth/Invite"), "Invite");
const Reset = lazyRouteComponent(() => import("./features/auth/Reset"), "Reset");
const Welcome = lazyRouteComponent(() => import("./features/welcome/Welcome"), "Welcome");
const Setup = lazyRouteComponent(() => import("./features/setup/Setup"), "Setup");

type RouterContext = { auth: AuthValue };

const rootRoute = createRootRouteWithContext<RouterContext>()({
  component: () => <Outlet />,
});

const loginRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/login",
  beforeLoad: ({ context }) => {
    // Auth changes re-run the guard, so the redirect needs no imperative navigation.
    if (context.auth.isAuthenticated) {
      throw redirect({ to: "/" });
    }
  },
  component: Login,
});

// Pathless layout for pages that need a session. The bank's return to the callback goes to the welcome screen, query and all.
const signedInRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: "signedIn",
  beforeLoad: ({ context: { auth }, matches }) => {
    // Pages needing nothing of the user are drawn while a saved session is checked.
    if (auth.isBootstrapping) return;
    if (!auth.isAuthenticated) throw redirect({ to: "/login" });
    const entering = (route: { id: string }) => matches.some((m) => m.routeId === route.id);

    const welcomePending = auth.user?.welcomeDone === false;
    const onWelcome = entering(welcomeRoute);
    if (welcomePending && !onWelcome) {
      if (entering(connectionsCallbackRoute)) {
        // Byte for byte: the router's parsed search would retype numeric-looking values.
        const callback = window.location.search.replace(/^\?/, "");
        throw redirect({ to: "/welcome", search: { step: "bank", callback } });
      }
      throw redirect({ to: "/welcome" });
    }
    if (!welcomePending && onWelcome) throw redirect({ to: "/" });

    if (matches.some((m) => m.staticData.adminOnly) && auth.user?.role !== "admin") {
      throw redirect({ to: "/" });
    }
  },
});

const appRoute = createRoute({
  getParentRoute: () => signedInRoute,
  id: "app",
  component: RootLayout,
});

const indexRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/",
  staticData: { beforeSession: true },
  component: Dashboard,
});

const accountsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/accounts",
  staticData: { beforeSession: true },
  component: Accounts,
});

const investmentsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/investments",
  staticData: { beforeSession: true },
  component: Investments,
});

const budgetRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/budget",
  component: Budget,
});

const budgetIndexRoute = createRoute({
  getParentRoute: () => budgetRoute,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/budget/overview" });
  },
});

const budgetOverviewRoute = createRoute({
  getParentRoute: () => budgetRoute,
  path: "overview",
  staticData: { beforeSession: true },
  component: BudgetOverview,
});

const budgetTransactionsRoute = createRoute({
  getParentRoute: () => budgetRoute,
  path: "transactions",
  component: TransactionsMode,
});

const budgetReviewRoute = createRoute({
  getParentRoute: () => budgetRoute,
  path: "review",
  staticData: { beforeSession: true },
  component: ReviewMode,
});

const transactionsRedirectRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/transactions",
  beforeLoad: () => {
    throw redirect({ to: "/budget/transactions" });
  },
});

const settingsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/settings",
  component: SettingsLayout,
});

const settingsIndexRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "/",
  beforeLoad: () => {
    if (!isPhone()) throw redirect({ to: "/settings/general" });
  },
  component: SettingsHome,
});

const settingsGeneralRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "general",
  component: SettingsGeneral,
});

const settingsAccountRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "account",
  component: SettingsAccount,
});

const settingsConnectionsRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "connections",
  component: SettingsConnections,
});

const settingsBudgetRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "budget",
  component: SettingsBudget,
});

const settingsUsersRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "users",
  staticData: { adminOnly: true },
  component: SettingsUsers,
});

const settingsServerRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "server",
  staticData: { adminOnly: true },
  component: SettingsServer,
});

const connectionsCallbackRoute = createRoute({
  getParentRoute: () => signedInRoute,
  path: "/connections/callback",
  component: ConnectionCallback,
});

const inviteRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/invite/$token",
  component: Invite,
});

const setupRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/setup",
  beforeLoad: ({ context }) => {
    if (context.auth.isAuthenticated) throw redirect({ to: "/" });
  },
  component: Setup,
});

const resetRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/reset/$token",
  component: Reset,
});

const welcomeRoute = createRoute({
  getParentRoute: () => signedInRoute,
  path: "/welcome",
  validateSearch: (search: Record<string, unknown>): { step?: "bank"; callback?: string } => ({
    ...(search.step === "bank" ? { step: "bank" as const } : {}),
    ...(typeof search.callback === "string" ? { callback: search.callback } : {}),
  }),
  component: Welcome,
});

const settingsRouteWithChildren = settingsRoute.addChildren([
  settingsIndexRoute,
  settingsGeneralRoute,
  settingsAccountRoute,
  settingsConnectionsRoute,
  settingsBudgetRoute,
  settingsUsersRoute,
  settingsServerRoute,
]);

export const routeTree = rootRoute.addChildren([
  loginRoute,
  setupRoute,
  inviteRoute,
  resetRoute,
  signedInRoute.addChildren([
    welcomeRoute,
    connectionsCallbackRoute,
    appRoute.addChildren([
      indexRoute,
      accountsRoute,
      investmentsRoute,
      budgetRoute.addChildren([budgetIndexRoute, budgetOverviewRoute, budgetTransactionsRoute, budgetReviewRoute]),
      transactionsRedirectRoute,
      settingsRouteWithChildren,
    ]),
  ]),
]);

export const router = createRouter({
  routeTree,
  context: { auth: undefined! },
  defaultPreload: "intent",
  defaultErrorComponent: CrashPage,
  ...scrollRestorationOptions,
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
  interface StaticDataRouteOption {
    adminOnly?: boolean;
    /** Drawn while a saved session is checked, so the page must read nothing of the user. */
    beforeSession?: boolean;
  }
}
