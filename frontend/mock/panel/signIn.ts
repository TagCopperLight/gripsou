import { setAuthToken } from "../../src/api/client.ts";

const STARTED_KEY = "gripsou.mock.started";

if (!localStorage.getItem(STARTED_KEY)) {
  localStorage.setItem(STARTED_KEY, "1");
  setAuthToken("mock", true);
}
