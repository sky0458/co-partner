// The session credential is exclusively the server's HttpOnly cookie.
export type WebSession = {
  session_id: string;
  principal_id: string;
  display_name: string;
  login: string;
  admin: boolean;
  expires_at: number;
  csrf: string;
};
export type WebStatus =
  | { authenticated: true; session: WebSession }
  | { authenticated: false; csrf: string };
export const localRequest = {
  credentials: "same-origin" as const,
  mode: "same-origin" as const,
  redirect: "error" as const,
  cache: "no-store" as const,
};
function checkSession(s: WebSession): WebSession {
  if (
    !s ||
    typeof s.session_id !== "string" ||
    !s.session_id ||
    typeof s.principal_id !== "string" ||
    !s.principal_id ||
    typeof s.csrf !== "string" ||
    !s.csrf ||
    typeof s.login !== "string" ||
    typeof s.display_name !== "string" ||
    typeof s.admin !== "boolean" ||
    !Number.isSafeInteger(s.expires_at) ||
    s.expires_at <= Date.now() / 1000
  )
    throw Error("会话状态无效，请重新登录。");
  return s;
}
export async function getWebStatus(): Promise<WebStatus> {
  const r = await fetch("/ui/web/status", localRequest);
  if (!r.ok) throw Error("无法确认登录状态，请重试。");
  const x = await r.json();
  if (x.authenticated === true)
    return { authenticated: true, session: checkSession(x.session) };
  if (x.authenticated === false && typeof x.csrf === "string" && x.csrf)
    return { authenticated: false, csrf: x.csrf };
  throw Error("服务未返回有效登录状态。");
}
export async function signInWeb(login: string, password: string) {
  // Synchronize with the browser's current challenge just before the single
  // credential-bearing POST (an old tab can remain open past the cookie TTL).
  const status = await getWebStatus();
  if (status.authenticated) throw Error("登录状态已在其他标签页更新，请刷新。");
  const csrf = status.csrf;
  const r = await fetch("/ui/web/login", {
    ...localRequest,
    method: "POST",
    headers: { "Content-Type": "application/json", "X-CP-CSRF": csrf },
    body: JSON.stringify({ login, password, csrf }),
  });
  if (!r.ok)
    throw Error(
      r.status === 429
        ? "尝试过于频繁，请稍后再试。"
        : "登录未成功，请检查账号、密码或刷新重试。",
    );
  return checkSession((await r.json()).session);
}
