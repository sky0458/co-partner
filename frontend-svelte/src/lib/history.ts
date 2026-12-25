export const historicalStatuses = {
  COMPLETED: "历史已完成",
  CANDIDATE_DELIVERED: "候选版本已交付",
  DEVICE_UNVERIFIED: "实机未验证",
  PARTIAL: "部分完成",
  UNKNOWN: "状态待核实",
} as const;
export type HistoricalStatus = keyof typeof historicalStatuses;
export type HistoricalLink =
  | { mode: "metadata" }
  | { mode: "existing"; project_id: string }
  | { mode: "create_trusted"; target_ref: string; policy: object };
export type HistoricalTask = {
  key: string;
  title: string;
  external_status: HistoricalStatus;
  completed_at: string | null;
  evidence_at: string;
  source: string;
  source_url: string | null;
  commit_sha: string | null;
  ci_url: string | null;
  notes: string;
};
export type HistoricalProject = {
  key: string;
  name: string;
  repository_url: string | null;
  owner_principal_id: string | null;
  link: HistoricalLink;
  tasks: HistoricalTask[];
};
export type HistoricalBatch = {
  batch_id: string;
  projects: HistoricalProject[];
};
export type HistoricalPreview = {
  preview_id: string;
  digest: string;
  expires_at_ms: number;
  kind: string;
  projects: {
    key: string;
    name: string;
    owner_principal_id: string;
    repository_url: string | null;
    history_exists: boolean;
    linked_project_id: string | null;
    create_project: boolean;
    trusted_repository: boolean;
    new_tasks: number;
    unchanged_tasks: number;
    tasks: { key: string; disposition: "NEW" | "UNCHANGED" }[];
  }[];
};
export type HistoricalReceipt =
  | {
      receipt_limited?: false;
      batch_id: string;
      kind: string;
      new_tasks: number;
      imported_by: string;
      imported_at_ms: number;
      projects: {
        history_id: string;
        linked_project_id: string | null;
        key: string;
        task_ids: string[];
      }[];
    }
  | {
      batch_id: string;
      kind: string;
      success: true;
      receipt_limited: true;
      request_digest: string;
    };
export type HistoricalPreviewResult =
  HistoricalPreview | { alreadyImported: true; receipt: HistoricalReceipt };
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const projectKey = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const taskKey = /^[a-zA-Z0-9._:-]+$/;
function object(v: unknown, what: string): Record<string, unknown> {
  if (!v || typeof v !== "object" || Array.isArray(v))
    throw Error(what + "必须为对象");
  return v as Record<string, unknown>;
}
function string(v: unknown, what: string): string {
  if (typeof v !== "string" || !v.trim()) throw Error(what + "不能为空");
  return v;
}
function optionalString(v: unknown, what: string) {
  return v === null || v === undefined ? null : string(v, what);
}
function timestamp(v: unknown, what: string) {
  const s = string(v, what);
  if (
    !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$/.test(
      s,
    ) ||
    !Number.isFinite(Date.parse(s))
  )
    throw Error(what + "必须为带时区的 RFC3339 时间");
  return s;
}
function safeLink(v: unknown, what: string) {
  const s = optionalString(v, what);
  if (!s) return null;
  let url: URL;
  try {
    url = new URL(s);
  } catch {
    throw Error(what + "不是有效 URL");
  }
  if (url.protocol !== "https:" || url.username || url.password)
    throw Error(what + "须为不含账号口令的 HTTPS URL");
  return s;
}
/**
 * Validate and project only known historical fields. Inbound selectors are
 * deliberately reset; neither an uploaded file nor its claimed owner may
 * silently create an executable project or select a principal.
 */
export function parseHistoricalBatch(input: string): HistoricalBatch {
  const root = object(JSON.parse(input), "批次");
  if (typeof root.batch_id !== "string" || !uuid.test(root.batch_id))
    throw Error("批次 ID 必须为规范 UUID");
  if (!Array.isArray(root.projects) || !root.projects.length)
    throw Error("批次必须包含项目");
  if (root.projects.length > 20) throw Error("每批最多20个项目，请拆分批次");
  let taskCount = 0;
  const keys = new Set<string>();
  const projects = root.projects.map((raw, i) => {
    const p = object(raw, "项目 " + (i + 1));
    const key = string(p.key, "项目标识");
    if (!projectKey.test(key) || keys.has(key))
      throw Error("项目标识无效或重复：" + key);
    keys.add(key);
    if (!Array.isArray(p.tasks)) throw Error("项目任务必须为数组：" + key);
    taskCount += p.tasks.length;
    if (taskCount > 200) throw Error("每批最多200条任务，请拆分批次");
    const taskKeys = new Set<string>();
    // Trust neither execution links nor owners in an imported file. The
    // operator must choose the actual live principal/link for each project.
    const tasks = p.tasks.map((rawTask): HistoricalTask => {
      const t = object(rawTask, "历史任务");
      const tk = string(t.key, "任务标识");
      if (!taskKey.test(tk) || taskKeys.has(tk))
        throw Error("任务标识无效或重复：" + tk);
      taskKeys.add(tk);
      const status = string(t.external_status, "外部状态");
      if (!Object.hasOwn(historicalStatuses, status))
        throw Error("不支持的外部状态：" + status);
      const sha = optionalString(t.commit_sha, "提交 SHA");
      if (sha && !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(sha))
        throw Error("提交 SHA 必须为完整的小写 40/64 位哈希");
      return {
        key: tk,
        title: string(t.title, "标题"),
        external_status: status as HistoricalStatus,
        completed_at:
          t.completed_at == null ? null : timestamp(t.completed_at, "完成时间"),
        evidence_at: timestamp(t.evidence_at, "证据时间"),
        source: string(t.source, "证据来源"),
        source_url: safeLink(t.source_url, "来源 URL"),
        commit_sha: sha,
        ci_url: safeLink(t.ci_url, "CI URL"),
        notes: typeof t.notes === "string" ? t.notes : "",
      };
    });
    return {
      key,
      name: string(p.name, "项目名称"),
      repository_url: safeLink(p.repository_url, "仓库 URL"),
      owner_principal_id: null,
      link: { mode: "metadata" } as const,
      tasks,
    };
  });
  return { batch_id: root.batch_id, projects };
}
export function readyForPreview(batch: HistoricalBatch) {
  return batch.projects.every(
    (p) =>
      !!p.owner_principal_id &&
      uuid.test(p.owner_principal_id) &&
      (p.link.mode === "metadata" ||
        (p.link.mode === "existing" && uuid.test(p.link.project_id)) ||
        (p.link.mode === "create_trusted" &&
          !!p.repository_url &&
          /^refs\/heads\/.+/.test(p.link.target_ref))),
  );
}
export function historyStatusLabel(v: unknown) {
  return (
    historicalStatuses[String(v) as HistoricalStatus] ?? String(v ?? "未知")
  );
}
