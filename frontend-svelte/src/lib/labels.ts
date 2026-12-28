/**
 * Single source of truth for Chinese UI labels, raw enum preservation,
 * priority bands, time formatting, and safe Markdown rendering.
 */

export const PIPELINE_STAGES = [
  { key: "TODO", label: "未开始", hint: "草稿 / 待执行" },
  { key: "DEVELOP", label: "开发", hint: "" },
  { key: "REVIEW", label: "Review", hint: "代码审查" },
  { key: "VALIDATE", label: "Test", hint: "最终测试验收" },
  { key: "DELIVER", label: "交付", hint: "" },
  { key: "DONE", label: "已完成", hint: "" },
] as const;

export const PHASES = ["DEVELOP", "REVIEW", "VALIDATE", "DELIVER"] as const;
export const LEGACY_PHASES = [
  "DEVELOP",
  "VALIDATE",
  "REVIEW",
  "DELIVER",
] as const;

/** Missing or malformed frozen policy is treated as legacy, not a relaxed gate. */
export function isAiNativeWorkflow(workflow: unknown): boolean {
  return Boolean(
    workflow &&
    typeof workflow === "object" &&
    typeof (workflow as { independent_test?: unknown }).independent_test ===
      "boolean",
  );
}

/** The run's frozen policy, never the project's current policy, determines its timeline. */
export function workflowPhaseOrder(workflow: unknown) {
  return isAiNativeWorkflow(workflow) ? PHASES : LEGACY_PHASES;
}

export const PHASE_LABEL: Record<string, string> = {
  DEVELOP: "开发",
  VALIDATE: "Test",
  REVIEW: "Review",
  DELIVER: "交付",
};

export const WORK_STATE_LABEL: Record<string, string> = {
  QUEUED: "排队中",
  RUNNING: "执行中",
  RETRY_WAIT: "等待重试",
  PAUSED: "已暂停",
  BLOCKED: "阻塞",
  NEEDS_INPUT: "待你决策",
  APPROVED: "已批准",
  CANCELLED: "已取消",
  DONE: "完成",
};

export const REQ_STATUS_LABEL: Record<string, string> = {
  DRAFT: "草稿",
  READY: "待执行",
  ACTIVE: "进行中",
  PAUSED: "已暂停",
  CANCELLING: "取消中",
  CANCELLED: "已取消",
  DONE: "已完成",
  EXTERNAL_COMPLETED: "外部完成",
  SUPERSEDED: "已被替代",
  ATTENTION: "需要关注",
};

export const EXEC_STATE_LABEL: Record<string, string> = {
  LEASED: "已领取",
  RUNNING: "运行中",
  SUCCEEDED: "成功",
  FAILED: "失败",
  BLOCKED: "阻塞",
  NEEDS_INPUT: "待决策",
  ABORTED: "已中止",
  EXPIRED: "已过期",
  LEASE_EXPIRED: "租约超时",
  REVOKED: "已撤权",
};

export const ROLE_INFO: Record<string, { label: string; desc: string }> = {
  OWNER: { label: "所有者", desc: "管理项目设置、策略、成员与交付授权" },
  EDITOR: { label: "编辑", desc: "创建与修改需求版本" },
  DISPATCHER: { label: "调度", desc: "激活运行、暂停与恢复执行" },
  DEVELOPER: {
    label: "通用 Agent",
    desc: "新流程可贯穿开发、Review 与 Test；独立性受项目策略控制",
  },
  VALIDATOR: {
    label: "专职 Test",
    desc: "可选专职角色，运行测试 / CI 并上报验证证据",
  },
  VERIFIER: { label: "核验", desc: "独立核验上报证据的可信性" },
  REVIEWER: {
    label: "专职 Review",
    desc: "可选专职角色，审查候选并给出批准或修改意见",
  },
  READER: { label: "只读", desc: "仅查看需求与进度" },
};

export const ROLE_TEMPLATES = [
  {
    key: "dev",
    label: "通用 Agent",
    roles: ["DEVELOPER"],
    desc: "默认贯穿开发、Review 与 Test，无需分别授权阶段角色",
  },
  {
    key: "val",
    label: "专职 Test",
    roles: ["VALIDATOR", "VERIFIER"],
    desc: "运行测试、CI 并独立核验证据",
  },
  {
    key: "rev",
    label: "专职 Review",
    roles: ["REVIEWER"],
    desc: "专职审查，是否独立由项目策略决定",
  },
  {
    key: "ro",
    label: "只读观察",
    roles: ["READER"],
    desc: "只能查看需求与进度",
  },
] as const;

export const SEVERITY_LABEL: Record<string, string> = {
  BLOCKER: "阻断",
  HIGH: "高",
  MEDIUM: "中",
  LOW: "低",
  INFO: "提示",
};

export const EVIDENCE_KIND_LABEL: Record<string, string> = {
  TEST: "测试",
  CI: "CI",
  BUILD: "构建",
  COMMIT: "提交",
  LOG: "日志",
  ARTIFACT: "产物",
  RECONCILIATION: "对账",
  DELIVERY: "交付",
};

export const EVIDENCE_VERIF_LABEL: Record<string, string> = {
  REPORTED: "待核验",
  VERIFIED: "已独立核验",
  REJECTED: "核验拒绝",
  CONFLICT: "证据冲突",
};

export const DELIVERY_MODE_LABEL: Record<string, string> = {
  MANUAL_ACCEPT: "人工认可",
  VERIFIED_MERGE: "验证后合并",
  VERIFIED_RELEASE: "验证后发布",
};

export const DELIVERY_STATE_LABEL: Record<string, string> = {
  AUTHORIZED: "已授权",
  IN_FLIGHT: "执行中",
  UNKNOWN: "状态待核实",
  ACCEPTED: "已交付",
  FAILED: "失败",
  CANCELLED: "已取消",
};

export const HISTORY_STATUS_LABEL: Record<string, string> = {
  COMPLETED: "已完成",
  CANDIDATE_DELIVERED: "候选已交付",
  DEVICE_UNVERIFIED: "未实机验证",
  PARTIAL: "部分完成",
  UNKNOWN: "未知",
};

export const ENGINE_PRESETS = [
  "claude-code",
  "codex-cli",
  "gemini-cli",
  "dot",
] as const;

export const CAPABILITY_PRESETS = [
  "rust",
  "typescript",
  "svelte",
  "test",
  "ci",
  "review",
  "android",
  "develop",
  "validate",
] as const;

export function priorityInfo(value: unknown): {
  band: "HIGH" | "MEDIUM" | "LOW";
  label: string;
  cls: string;
  num: number;
} {
  const num = typeof value === "number" ? value : 50;
  if (num >= 70) return { band: "HIGH", label: "高", cls: "pri-h", num };
  if (num >= 40) return { band: "MEDIUM", label: "中", cls: "pri-m", num };
  return { band: "LOW", label: "低", cls: "pri-l", num };
}

export function workBadgeTone(state: string): string {
  switch (state) {
    case "RUNNING":
      return "info";
    case "BLOCKED":
      return "bad";
    case "NEEDS_INPUT":
    case "PAUSED":
    case "RETRY_WAIT":
      return "warn";
    case "APPROVED":
    case "DONE":
      return "ok";
    default:
      return "";
  }
}

export function reqBadgeTone(status: string): string {
  switch (status) {
    case "READY":
      return "brand";
    case "ACTIVE":
      return "info";
    case "PAUSED":
    case "CANCELLING":
    case "ATTENTION":
      return "warn";
    case "DONE":
      return "ok";
    case "EXTERNAL_COMPLETED":
      return "info";
    case "SUPERSEDED":
      return "warn";
    default:
      return "";
  }
}

const exactFormatter = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
});

export function exactTime(msOrSec: unknown, isSeconds = false): string {
  if (typeof msOrSec !== "number" || msOrSec <= 0) return "—";
  const ms = isSeconds ? msOrSec * 1000 : msOrSec;
  return exactFormatter.format(ms);
}

export function relativeTime(msOrSec: unknown, isSeconds = false): string {
  if (typeof msOrSec !== "number" || msOrSec <= 0) return "—";
  const ms = isSeconds ? msOrSec * 1000 : msOrSec;
  const diff = Date.now() - ms;
  const abs = Math.abs(diff);
  const min = 60_000;
  const hour = 3_600_000;
  const day = 86_400_000;
  if (abs < min) return "刚刚";
  const text =
    abs < hour
      ? `${Math.round(abs / min)} 分钟`
      : abs < day
        ? `${Math.round(abs / hour)} 小时`
        : `${Math.round(abs / day)} 天`;
  return diff >= 0 ? `${text}前` : `${text}后`;
}

const SWATCHES = [
  "#5b5bd6",
  "#1f9d55",
  "#d97706",
  "#0284c7",
  "#7c3aed",
  "#c2410c",
  "#0f766e",
  "#db2777",
];

export function colorFor(key: string): string {
  let h = 0;
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) | 0;
  return SWATCHES[Math.abs(h) % SWATCHES.length];
}

export function shortSha(sha: unknown): string {
  if (typeof sha !== "string" || !sha) return "—";
  return sha.slice(0, 7);
}

export function freshKey(prefix = "web"): string {
  return `${prefix}-${crypto.randomUUID()}`;
}

export function defaultPolicyPreset(strict = false) {
  return {
    allowed_engines: [
      "claude-code",
      "codex-cli",
      "gemini-cli",
      "dot",
      "human-review",
    ],
    allowed_capabilities: [
      "rust",
      "typescript",
      "svelte",
      "develop",
      "validate",
      "review",
      "deliver",
      "test",
      "ci",
    ],
    allowed_paths: ["**"],
    max_parallel_executions: 3,
    max_attempts_per_phase: 8,
    max_failed_attempts_per_item: 10,
    lease: {
      default_seconds: 300,
      min_seconds: 60,
      max_seconds: 900,
      hard_deadline_seconds: 3600,
    },
    retry: {
      base_seconds: 10,
      max_seconds: 300,
      max_reconciliation_seconds: 1800,
    },
    validation: {
      required: [
        {
          check_key: strict ? "cargo-test" : "test",
          kind: "TEST",
          allowed_sources: ["trusted-validator", "local-runner"],
        },
      ],
    },
    review: {
      min_distinct_approvals: strict ? 2 : 1,
      blocking_severities: ["BLOCKER", "HIGH"],
      independent: strict,
    },
    workflow: { independent_test: strict },
    delivery: {
      allowed_modes: ["MANUAL_ACCEPT", "VERIFIED_MERGE"],
      require_owner_authorization: true,
    },
    resource_policy: {
      require_isolated_worktree: true,
      exclusive_keys: [],
    },
  };
}

export type MarkdownBlock =
  | { kind: "h3"; text: string }
  | { kind: "ul"; items: string[] }
  | { kind: "pre"; text: string }
  | { kind: "p"; text: string };

/** Parses Markdown into safe structured blocks (no raw HTML injection). */
export function parseMarkdownBlocks(raw: string): MarkdownBlock[] {
  const blocks: MarkdownBlock[] = [];
  const lines = raw.replace(/\r\n/g, "\n").split("\n");
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }
    if (line.startsWith("```")) {
      const buf: string[] = [];
      i++;
      while (i < lines.length && !lines[i].startsWith("```")) {
        buf.push(lines[i++]);
      }
      if (i < lines.length) i++;
      blocks.push({ kind: "pre", text: buf.join("\n") });
      continue;
    }
    const h = line.match(/^#{1,4}\s+(.*)$/);
    if (h) {
      blocks.push({ kind: "h3", text: h[1] });
      i++;
      continue;
    }
    if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*]\s+/, ""));
        i++;
      }
      blocks.push({ kind: "ul", items });
      continue;
    }
    const para: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !lines[i].startsWith("```") &&
      !/^#{1,4}\s+/.test(lines[i]) &&
      !/^\s*[-*]\s+/.test(lines[i])
    ) {
      para.push(lines[i++]);
    }
    blocks.push({ kind: "p", text: para.join(" ") });
  }
  return blocks;
}

export function splitInlineCode(
  text: string,
): Array<{ code: boolean; text: string }> {
  const parts: Array<{ code: boolean; text: string }> = [];
  let rest = text;
  while (rest.length > 0) {
    const start = rest.indexOf("`");
    if (start < 0) {
      parts.push({ code: false, text: rest });
      break;
    }
    const end = rest.indexOf("`", start + 1);
    if (end < 0) {
      parts.push({ code: false, text: rest });
      break;
    }
    if (start > 0) parts.push({ code: false, text: rest.slice(0, start) });
    parts.push({ code: true, text: rest.slice(start + 1, end) });
    rest = rest.slice(end + 1);
  }
  return parts;
}
