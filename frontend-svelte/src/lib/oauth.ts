// Browser is a public client. No client secret, no bearer in storage/URL, no homemade grant.
import * as oauth from "oauth4webapi";
export type Profile = {
  issuer: string;
  resource: string;
  origin: string;
  workbench_client_id: string;
};
const slot = "cp:pkce:v1";
const callback = () => location.origin + "/oauth/callback";
type Session = {
  profile: Profile;
  as: oauth.AuthorizationServer;
  client: oauth.Client;
  refresh?: string;
};
let session: Session | undefined,
  timer: ReturnType<typeof setTimeout> | undefined,
  generation = 0;
export async function getProfile(): Promise<Profile | null> {
  const r = await fetch("/ui/oauth", {
    redirect: "error",
    cache: "no-store",
    credentials: "omit",
  });
  if (r.status === 404) return null;
  if (!r.ok) throw Error("授权配置不可用");
  const p: Profile = await r.json();
  if (
    p.origin !== location.origin ||
    p.resource !== location.origin + "/mcp" ||
    new URL(p.issuer).protocol !== "https:" ||
    !p.workbench_client_id
  )
    throw Error("授权资源配置不匹配");
  return p;
}
async function metadata(p: Profile) {
  const issuer = new URL(p.issuer);
  const r = await oauth.discoveryRequest(issuer, {
    algorithm: p.issuer === p.origin ? "oauth2" : "oidc",
  });
  const as = await oauth.processDiscoveryResponse(issuer, r);
  if (
    !as.code_challenge_methods_supported?.includes("S256") ||
    !as.authorization_endpoint ||
    !as.token_endpoint ||
    !as.revocation_endpoint
  )
    throw Error("授权服务未声明所需的标准能力");
  for (const url of [
    as.authorization_endpoint,
    as.token_endpoint,
    as.revocation_endpoint,
  ]) {
    const u = new URL(url);
    if (u.origin !== issuer.origin || u.username || u.password || u.hash)
      throw Error("拒绝跨信任域端点");
  }
  return as;
}
export async function start(p: Profile, admin = false) {
  const as = await metadata(p),
    verifier = oauth.generateRandomCodeVerifier(),
    state = oauth.generateRandomState();
  const dest = new URL(as.authorization_endpoint!);
  dest.search = new URLSearchParams({
    client_id: p.workbench_client_id,
    redirect_uri: callback(),
    response_type: "code",
    scope: admin ? "co-partner:mcp co-partner:admin" : "co-partner:mcp",
    resource: p.resource,
    state,
    code_challenge: await oauth.calculatePKCECodeChallenge(verifier),
    code_challenge_method: "S256",
  }).toString();
  sessionStorage.setItem(
    slot,
    JSON.stringify({
      issuer: p.issuer,
      resource: p.resource,
      client: p.workbench_client_id,
      state,
      verifier,
      deadline: Date.now() + 300000,
    }),
  );
  location.assign(dest);
}
export async function complete(
  p: Profile,
  params: URL,
  onToken: (s: string) => void,
  onError: () => void,
) {
  const saved = sessionStorage.getItem(slot);
  sessionStorage.removeItem(slot);
  if (!saved) throw Error("登录状态不存在，请重试");
  const pending = JSON.parse(saved);
  if (
    pending.deadline < Date.now() ||
    pending.issuer !== p.issuer ||
    pending.resource !== p.resource ||
    pending.client !== p.workbench_client_id
  )
    throw Error("登录超时或配置变化");
  const as = await metadata(p),
    client = { client_id: p.workbench_client_id },
    cb = oauth.validateAuthResponse(as, client, params, pending.state);
  const r = await oauth.authorizationCodeGrantRequest(
    as,
    client,
    oauth.None(),
    cb,
    callback(),
    pending.verifier,
    { additionalParameters: { resource: p.resource } },
  );
  const t = await oauth.processAuthorizationCodeResponse(as, client, r);
  const epoch = ++generation;
  session = { profile: p, as, client };
  install(t, epoch);
  function install(token: oauth.TokenEndpointResponse, g: number) {
    if (!session || generation !== g) return;
    if (
      token.token_type.toLowerCase() !== "bearer" ||
      !token.refresh_token ||
      !token.expires_in ||
      token.expires_in > 3600
    )
      throw Error("授权方没有返回可续期的短期令牌");
    session.refresh = token.refresh_token;
    onToken(token.access_token);
    clearTimeout(timer);
    timer = setTimeout(
      async () => {
        const s = session;
        if (!s?.refresh || generation !== g) return;
        try {
          const rr = await oauth.refreshTokenGrantRequest(
            s.as,
            s.client,
            oauth.None(),
            s.refresh,
            { additionalParameters: { resource: s.profile.resource } },
          );
          const tt = await oauth.processRefreshTokenResponse(
            s.as,
            s.client,
            rr,
          );
          if (tt.refresh_token === s.refresh) throw Error("未轮换");
          install(tt, g);
        } catch {
          if (generation === g) {
            generation++;
            session = undefined;
            onError();
          }
        }
      },
      Math.max(
        500,
        (token.expires_in - Math.min(30, token.expires_in / 3)) * 1000,
      ),
    );
  }
}
export async function end() {
  generation++;
  clearTimeout(timer);
  const s = session;
  session = undefined;
  sessionStorage.removeItem(slot);
  if (s?.refresh) {
    const r = await oauth.revocationRequest(
      s.as,
      s.client,
      oauth.None(),
      s.refresh,
      { additionalParameters: { token_type_hint: "refresh_token" } },
    );
    await oauth.processRevocationResponse(r);
  }
}
