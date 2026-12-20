/** 续写规划的视图类型与纯解析函数。无 server-only 约束，客户端可安全引用。 */
import type { IssueSeverity, IssueStatus, Tone } from "@/lib/domain";

/** 证据引用：可指向原文章节、记忆条目或（连续性检查时的）草稿正文。 */
export type EvidenceRef = {
  kind: "chapter" | "memory" | "draft";
  chapterId?: string;
  entryId?: string;
  draftId?: string;
  startOffset?: number;
  endOffset?: number;
  excerpt?: string;
};

export type BranchMode = "follow_mainline" | "free";

export type OutlineSourceRelation = "follow" | "adapt" | "original";

export const BRANCH_MODE_LABEL: Record<BranchMode, string> = {
  follow_mainline: "参照原著主线",
  free: "自由分支",
};

export const SOURCE_RELATION_LABEL: Record<OutlineSourceRelation, string> = {
  follow: "沿用原著",
  adapt: "微调原著",
  original: "间隙原创",
};

export const SOURCE_RELATION_TONE: Record<OutlineSourceRelation, Tone> = {
  follow: "info",
  adapt: "warning",
  original: "success",
};

export type OutlineItem = {
  index: number;
  chapterNumber?: number;
  title: string;
  summary: string;
  beats: string[];
  relatedThreads: string[];
  sourceRelation?: OutlineSourceRelation;
  originalChapterRef?: string;
};

export type PlanStatus = "draft" | "active" | "done";

export type AutoFixMode = "error_only" | "none" | "all";
export type LengthMode = "auto_arc" | "fixed";
export type ArcStatus = "continuing" | "concluding";
export type StopReason = "concluded" | "target_reached" | "safety_cap";
export type ConstraintStrength = "hard" | "reference";

export type RequirementItemKind =
  | "source_reference"
  | "must_preserve"
  | "redline"
  | "style_preference"
  | "custom";

export type DirectionItemKind =
  | "theme"
  | "starting_point"
  | "rough_arc"
  | "must_write"
  | "closing_goal"
  | "custom";

export type RequirementItem = {
  id: string;
  kind: RequirementItemKind;
  label?: string;
  content: string;
  strength: ConstraintStrength;
};

export type DirectionItem = {
  id: string;
  kind: DirectionItemKind;
  label?: string;
  content: string;
  strength: ConstraintStrength;
};

export type ArcCompletedNode = {
  title: string;
  chapterNumbers: number[];
  summary?: string;
};

export type ArcPendingGoal = {
  title: string;
  kind?: string;
  note?: string;
};

export type ArcProgressView = {
  roughTrajectory: string;
  completedNodes: ArcCompletedNode[];
  pendingGoals: ArcPendingGoal[];
  lastRound?: number;
  updatedAt?: string | null;
};

export type ConflictDetail = {
  draftId: string;
  chapterNumber: number;
  chapterTitle: string;
  issueId: string;
  category: string;
  description: string;
  excerpt?: string | null;
  targetRef?: string | null;
};

export type MigrationPreviewResponse = {
  requirementCandidates: RequirementItem[];
  directionCandidates: DirectionItem[];
  legacyRequirement: string;
  legacySummary: string;
};

export const REQUIREMENT_KIND_META: Record<
  RequirementItemKind,
  { label: string; placeholder: string; defaultStrength: ConstraintStrength; locked: boolean }
> = {
  source_reference: {
    label: "原著参照",
    placeholder: "描述需要参照的原著章节、人物或事件，系统将据此检索相关原著与故事记忆…",
    defaultStrength: "reference",
    locked: true,
  },
  must_preserve: {
    label: "必须保留",
    placeholder: "例如：保留主角谨慎重情的性格底色，保留与师兄的羁绊…",
    defaultStrength: "hard",
    locked: true,
  },
  redline: {
    label: "创作红线",
    placeholder: "例如：少年阶段维持兄妹情分，不可提前捅破感情线…",
    defaultStrength: "hard",
    locked: true,
  },
  style_preference: {
    label: "文风偏好",
    placeholder: "例如：第一人称克制白描，悬疑节奏紧凑，对话自然生活化…",
    defaultStrength: "reference",
    locked: true,
  },
  custom: {
    label: "自定义",
    placeholder: "填写自定义创作要求（默认作参考，可切换为硬要求/红线）…",
    defaultStrength: "reference",
    locked: false,
  },
};

export const DIRECTION_KIND_META: Record<
  DirectionItemKind,
  { label: string; placeholder: string; defaultStrength: ConstraintStrength; locked: boolean }
> = {
  theme: {
    label: "主题",
    placeholder: "例如：少年义气与旧案执念的交锋…",
    defaultStrength: "reference",
    locked: true,
  },
  starting_point: {
    label: "起点",
    placeholder: "例如：收到故人急信后，二人暂缓行程转道青河镇…",
    defaultStrength: "reference",
    locked: true,
  },
  rough_arc: {
    label: "大致走向",
    placeholder: "例如：先查怪灯异象，再顺藤摸瓜揭开背后旧账，具体侦破节奏由 AI 安排…",
    defaultStrength: "reference",
    locked: true,
  },
  must_write: {
    label: "必写情节",
    placeholder: "例如：必须在夜雨破庙中揭穿假道士的真实身份…",
    defaultStrength: "hard",
    locked: true,
  },
  closing_goal: {
    label: "收束目标",
    placeholder: "例如：怪灯案水落石出后，安顿好镇民并自然接回赴京主线…",
    defaultStrength: "hard",
    locked: true,
  },
  custom: {
    label: "自定义",
    placeholder: "填写自定义方向条目（默认作参考，可切换为必写情节/硬要求）…",
    defaultStrength: "reference",
    locked: false,
  },
};

export type CreationSettingsView = {
  startChapterId: string | null;
  configuredStartChapterId?: string | null;
  startChapterNumber: number | null;
  startChapterTitle: string | null;
  isDefaultLastChapter: boolean;
  startChapterMissing?: boolean;
  requirement: string;
  requirementItems?: RequirementItem[];
  legacyRequirementMigrated?: boolean;
  chaptersPerRound?: number;
  branchMode?: BranchMode;
  autoFixMode?: AutoFixMode;
  batchReview?: boolean;
  batchMemory?: boolean;
  coreMemoryFirst?: boolean;
  maxChaptersPerRun?: number;
  targetDraftChars?: number;
  updatedAt: string | null;
};

export type AutoContinueOptions = {
  planId: string;
  profileId: string;
  lengthMode: LengthMode;
  chaptersPerRound?: number;
  targetChapters?: number | null;
  maxChaptersPerRun?: number;
  autoFixMode?: AutoFixMode;
  batchReview?: boolean;
  batchMemory?: boolean;
  coreMemoryFirst?: boolean;
  stageNote?: string;
};

export type WorkflowEstimate = {
  estimatedRequestsMin: number;
  estimatedRequestsMax: number;
  legacyRequestsEstimate: number;
  estimatedRounds: number;
  maxChaptersPerRun: number;
  lengthMode: LengthMode;
  targetChapters: number | null;
  contextCharsPerChapter: number;
  preview?: import("@/lib/ai/preview").RunPreview;
};

export type ContinuationPlanView = {
  id: string;
  workId?: string | null;
  projectId: string;
  direction: string;
  summary: string | null;
  outline: OutlineItem[];
  relatedThreads: string[];
  status: PlanStatus;
  version: number;
  draftCount: number;
  firstChapterNumber?: number;
  startChapterId?: string | null;
  startChapterNumber?: number | null;
  startChapterTitle?: string | null;
  creationRequirement?: string;
  requirementItems?: RequirementItem[];
  directionItems?: DirectionItem[];
  arcProgress?: ArcProgressView | null;
  legacyMigrated?: boolean;
  branchMode?: BranchMode;
  refEndChapterNumber?: number | null;
  continuationScope?: "project_end" | null;
  arcStatus?: ArcStatus | null;
  isBranch?: boolean;
  createdAt: string;
  updatedAt: string;
};

export function formatPlanStartLabel(plan: Pick<ContinuationPlanView, "startChapterNumber" | "startChapterTitle" | "isBranch" | "firstChapterNumber" | "continuationScope">): string {
  if (plan.continuationScope === "project_end" && plan.firstChapterNumber) {
    return `从第 ${plan.firstChapterNumber} 章开始`;
  }
  if (plan.startChapterNumber && plan.startChapterNumber > 0) {
    return plan.isBranch
      ? `从第 ${plan.startChapterNumber} 章开始（创作分支）`
      : `从第 ${plan.startChapterNumber} 章开始`;
  }
  return "全书末尾续写";
}

export function summarizeRequirement(text: string | null | undefined, maxChars = 90): string {
  const clean = (text ?? "").replace(/\s+/g, " ").trim();
  if (!clean) return "";
  return clean.length > maxChars ? `${clean.slice(0, maxChars)}…` : clean;
}

export type ChapterMatch<T> = {
  chapter: T;
  ordinal: number;
};

/**
 * 按「全书顺序号（1–N）」或「卷名/章名关键词」定位章节，兼容按卷重新计章号的多卷小说。
 */
export function resolveChapterInput<
  T extends {
    id: string;
    normalizedIndex: number;
    rawTitle: string;
    volumeTitle?: string | null;
  },
>(
  chapters: T[],
  rawInput: string,
): {
  chapter: T | null;
  ordinal: number | null;
  matches: ChapterMatch<T>[];
  error: string | null;
} {
  const total = chapters.length;
  if (total === 0) {
    return { chapter: null, ordinal: null, matches: [], error: "项目尚无章节。" };
  }
  const trimmed = rawInput.trim();
  if (!trimmed) {
    const last = chapters[total - 1];
    return {
      chapter: last,
      ordinal: total,
      matches: [{ chapter: last, ordinal: total }],
      error: null,
    };
  }
  if (/^\d+$/.test(trimmed)) {
    const ordinal = Number(trimmed);
    if (!Number.isInteger(ordinal) || ordinal < 1 || ordinal > total) {
      return {
        chapter: null,
        ordinal: null,
        matches: [],
        error: `未找到全书第 ${trimmed} 章（共 ${total} 章，请输入 1–${total}，或输入卷名/章名关键词）。`,
      };
    }
    const matched = chapters[ordinal - 1];
    return {
      chapter: matched,
      ordinal,
      matches: [{ chapter: matched, ordinal }],
      error: null,
    };
  }
  const keywords = trimmed
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean);
  const matches: ChapterMatch<T>[] = [];
  for (let i = 0; i < total; i++) {
    const ch = chapters[i];
    const haystack = `${ch.volumeTitle ?? ""} ${ch.rawTitle}`.toLowerCase();
    if (keywords.every((kw) => haystack.includes(kw))) {
      matches.push({ chapter: ch, ordinal: i + 1 });
      if (matches.length >= 6) break;
    }
  }
  if (matches.length === 0) {
    return {
      chapter: null,
      ordinal: null,
      matches: [],
      error: `未找到包含「${trimmed}」的章节，请尝试输入全书序号（1–${total}）或其他关键词。`,
    };
  }
  return {
    chapter: matches[0].chapter,
    ordinal: matches[0].ordinal,
    matches,
    error: null,
  };
}

export type MemoryUpdateStatus = "none" | "proposed" | "applied";

export type DraftChapterView = {
  id: string;
  projectId: string;
  planId: string | null;
  index: number;
  chapterNumber?: number;
  title: string | null;
  content: string;
  outlineItem: OutlineItem | null;
  version: number;
  memoryUpdateStatus: MemoryUpdateStatus;
  /** 上一次连续性检查完成的时间；从未检查过为 null。 */
  continuityCheckedAt: string | null;
  createdAt: string;
  updatedAt: string;
};

/** 连续性检查产出的问题。draftId 非空表示由某一章草稿的检查产出。 */
export type ContinuityIssueView = {
  id: string;
  projectId: string;
  draftId: string | null;
  category: string;
  severity: IssueSeverity;
  description: string;
  evidence: EvidenceRef[];
  status: IssueStatus;
  createdAt: string;
  updatedAt: string;
};

export const PLAN_STATUS_LABEL: Record<PlanStatus, string> = {
  draft: "候选方向",
  active: "已选定",
  done: "已完成",
};

export const PLAN_STATUS_TONE: Record<PlanStatus, Tone> = {
  draft: "muted",
  active: "success",
  done: "info",
};

export const MEMORY_UPDATE_LABEL: Record<MemoryUpdateStatus, string> = {
  none: "未处理",
  proposed: "有记忆提案",
  applied: "记忆已更新",
};

export const MEMORY_UPDATE_TONE: Record<MemoryUpdateStatus, Tone> = {
  none: "muted",
  proposed: "warning",
  applied: "success",
};

/** 连续性问题的类别。沿用 DB 中存储的中文类别名。 */
export const ISSUE_CATEGORY = {
  时间: "时间",
  因果: "因果",
  设定: "设定",
  "人物认知": "人物认知",
  视角: "视角",
  顺序: "顺序",
  其他: "其他",
} as const;
export type IssueCategory = keyof typeof ISSUE_CATEGORY;

export const ISSUE_CATEGORY_TONE: Record<string, Tone> = {
  时间: "warning",
  因果: "destructive",
  设定: "destructive",
  人物认知: "warning",
  视角: "info",
  顺序: "info",
  其他: "muted",
};

export const ISSUE_SEVERITY_TONE: Record<IssueSeverity, Tone> = {
  info: "info",
  warning: "warning",
  error: "destructive",
};

export const ISSUE_STATUS_TONE: Record<IssueStatus, Tone> = {
  open: "warning",
  accepted: "info",
  ignored: "muted",
  resolved: "success",
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function toStringArray(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.filter((v): v is string => typeof v === "string");
}

function toOutlineItem(value: unknown, fallbackIndex: number): OutlineItem | null {
  if (!isRecord(value)) return null;
  const title = typeof value.title === "string" ? value.title : "";
  if (!title.trim()) return null;
  const rawIndex = value.index;
  const sourceRelation =
    value.sourceRelation === "follow" ||
    value.sourceRelation === "adapt" ||
    value.sourceRelation === "original"
      ? value.sourceRelation
      : undefined;
  const originalChapterRef =
    typeof value.originalChapterRef === "string" && value.originalChapterRef.trim()
      ? value.originalChapterRef.trim()
      : undefined;
  return {
    index: typeof rawIndex === "number" && Number.isFinite(rawIndex) ? rawIndex : fallbackIndex,
    title,
    summary: typeof value.summary === "string" ? value.summary : "",
    beats: toStringArray(value.beats),
    relatedThreads: toStringArray(value.relatedThreads),
    ...(sourceRelation ? { sourceRelation } : {}),
    ...(originalChapterRef ? { originalChapterRef } : {}),
  };
}

export function parseOutline(json: string | null | undefined): OutlineItem[] {
  if (!json) return [];
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  const items: OutlineItem[] = [];
  parsed.forEach((raw, i) => {
    const item = toOutlineItem(raw, i + 1);
    if (item) items.push(item);
  });
  return items;
}

export function parseOutlineItem(json: string | null | undefined): OutlineItem | null {
  if (!json) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return null;
  }
  return toOutlineItem(parsed, 1);
}

export function parseEvidence(json: string | null | undefined): EvidenceRef[] {
  if (!json) return [];
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  return parsed.filter((e): e is EvidenceRef => {
    if (!isRecord(e)) return false;
    return e.kind === "chapter" || e.kind === "memory" || e.kind === "draft";
  });
}

export function parseStringArray(json: string | null | undefined): string[] {
  if (!json) return [];
  try {
    return toStringArray(JSON.parse(json));
  } catch {
    return [];
  }
}

export function isPlanStatus(value: string): value is PlanStatus {
  return value === "draft" || value === "active" || value === "done";
}

export function isIssueStatus(value: string): value is IssueStatus {
  return value === "open" || value === "accepted" || value === "ignored" || value === "resolved";
}

export function isIssueSeverity(value: string): value is IssueSeverity {
  return value === "info" || value === "warning" || value === "error";
}

export type AutomaticContinuationProgress = {
  id: string;
  status: string;
  planId?: string;
  currentTask: string | null;
  step?: number;
  steps?: { taskType: string }[];
  round?: number;
  chaptersPerRound?: number;
  lengthMode?: LengthMode;
  targetChapters?: number | null;
  maxChaptersPerRun?: number | null;
  generatedInRun?: number;
  arcStatus?: ArcStatus | null;
  stopReason?: StopReason | null;
  pauseReason?: "manual" | "unresolved_conflict" | string | null;
  conflictDetails?: ConflictDetail[];
  run: import("@/lib/ai/runner").RunStatusView | null;
  taskRuns?: Record<string, import("@/lib/ai/runner").RunStatusView>;
  plan?: ContinuationPlanView | null;
};
