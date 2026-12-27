export type NavSection =
  "inbox" | "requirements" | "projects" | "connections" | "settings";

export type ProjectTab = "overview" | "members" | "policy" | "history";
export type SettingsTab = "account" | "sessions" | "appearance";

export type RouteState = {
  section: NavSection;
  projectId: string | null;
  projectTab: ProjectTab;
  requirementProjectId: string | null;
  requirementId: string | null;
  agentId: string | null;
  settingsTab: SettingsTab;
};

const UUID_RE =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

export function parseRoute(pathname: string): RouteState {
  const clean = pathname.replace(/^\/+|\/+$/g, "");
  const parts = clean ? clean.split("/") : [];
  const base: RouteState = {
    section: "requirements",
    projectId: null,
    projectTab: "overview",
    requirementProjectId: null,
    requirementId: null,
    agentId: null,
    settingsTab: "account",
  };
  if (parts.length === 0) return base;
  if (parts[0] === "inbox") return { ...base, section: "inbox" };
  if (parts[0] === "requirements") {
    if (
      parts.length === 3 &&
      UUID_RE.test(parts[1]) &&
      UUID_RE.test(parts[2])
    ) {
      return {
        ...base,
        section: "requirements",
        requirementProjectId: parts[1],
        requirementId: parts[2],
      };
    }
    if (parts.length === 2 && UUID_RE.test(parts[1])) {
      return { ...base, section: "requirements", requirementId: parts[1] };
    }
    return { ...base, section: "requirements" };
  }
  if (parts[0] === "projects") {
    if (parts.length >= 2 && UUID_RE.test(parts[1])) {
      const tab =
        parts[2] === "members" ||
        parts[2] === "policy" ||
        parts[2] === "history" ||
        parts[2] === "overview"
          ? parts[2]
          : "overview";
      return {
        ...base,
        section: "projects",
        projectId: parts[1],
        projectTab: tab,
      };
    }
    return { ...base, section: "projects" };
  }
  if (parts[0] === "connections") {
    if (parts.length === 2 && UUID_RE.test(parts[1])) {
      return { ...base, section: "connections", agentId: parts[1] };
    }
    return { ...base, section: "connections" };
  }
  if (parts[0] === "settings") return { ...base, section: "settings" };
  return base;
}

export function buildPath(
  r: Partial<RouteState> & { section: NavSection },
): string {
  switch (r.section) {
    case "inbox":
      return "/inbox";
    case "requirements":
      if (r.requirementProjectId && r.requirementId) {
        return `/requirements/${r.requirementProjectId}/${r.requirementId}`;
      }
      return "/requirements";
    case "projects":
      if (r.projectId) {
        const tab =
          r.projectTab && r.projectTab !== "overview" ? `/${r.projectTab}` : "";
        return `/projects/${r.projectId}${tab}`;
      }
      return "/projects";
    case "connections":
      return r.agentId ? `/connections/${r.agentId}` : "/connections";
    case "settings":
      return "/settings";
  }
}

class RouterStore {
  state = $state<RouteState>(parseRoute("/"));

  syncFromBrowser() {
    if (typeof location === "undefined") return;
    this.state = parseRoute(location.pathname);
  }

  navigate(
    next: Partial<RouteState> & { section: NavSection },
    opts: { replace?: boolean } = {},
  ) {
    const merged: RouteState = {
      section: next.section,
      projectId: next.projectId ?? null,
      projectTab: next.projectTab ?? "overview",
      requirementProjectId: next.requirementProjectId ?? null,
      requirementId: next.requirementId ?? null,
      agentId: next.agentId ?? null,
      settingsTab: next.settingsTab ?? this.state.settingsTab,
    };
    const path = buildPath(merged);
    this.state = merged;
    if (typeof history !== "undefined" && location.pathname !== path) {
      if (opts.replace) history.replaceState(null, "", path);
      else history.pushState(null, "", path);
    }
  }
}

export const router = new RouterStore();
