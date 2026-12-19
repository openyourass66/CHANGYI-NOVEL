/** 任务定义的类型契约。纯类型模块，便于任务定义与运行器共享。 */
import type { ChatUsage, ResolvedProfile } from "@/lib/ai/types";

/** 任务作用域：逐章（一单元一章）或整项目（单元由任务自定义）。 */
export type TaskScope = "chapter" | "project";

/** 任务入口：理解分析页或续写规划页。决定任务在哪个面板里被选择与启动。 */
export type TaskSurface = "analysis" | "continuation";

/** 运行载荷，序列化存入 AnalysisRun.inputRangeJson.payload。 */
export type RunPayload = {
  /** 章节范围（缺省＝全部）。 */
  chapterIds?: string[];
  /** 续写规划（章纲/草稿/连续性检查）。 */
  planId?: string;
  /** 单章草稿（生成/连续性检查/记忆增量）。 */
  draftId?: string;
  /** 仅生成该序号的章纲项。 */
  outlineIndex?: number;
  /** 章纲规划的目标章节数（缺省由任务决定）。 */
  outlineCount?: number;
  outlineMode?: "auto" | "manual";
  /** 在已有章纲/草稿基础上向后追加下一篇章纲。 */
  append?: boolean;
  appendOutline?: boolean;
  /** 追加下一篇章纲时的本篇补充要求（插话）。 */
  stageNote?: string;
  arcInstruction?: string;
  /** 参照原著主线时的对照原著起止章（全书 1-based 序号）。 */
  refStartChapter?: number;
  refEndChapter?: number;
  /** 针对性理解的检索目标（人物、事件或创作要求）。 */
  query?: string;
  /** 定向修订连续性问题时指定的问题 ID 列表。 */
  issueIds?: string[];
  /** 修订连续性问题保存后是否自动复检该章（默认 true）。 */
  autoRecheck?: boolean;
  /** 是否批量模式（批量硬伤审查 / 批量记忆沉淀）。 */
  batchMode?: boolean;
  /** 是否执行全篇通查。 */
  fullArc?: boolean;
  /** 自动修订的严重级别过滤。 */
  severityFilter?: "error_only" | "all";
};

/** 一个处理单元。逐章任务的单元即章节；整项目任务的单元由任务自定义。 */
export type TaskUnit = {
  id: string;
  label: string;
  /** 存在时，运行器会同步该章节的 analysisStatus。 */
  chapterId?: string;
};

/** 建 run 前的上下文（尚无 runId）。 */
export type TaskSetupCtx = {
  projectId: string;
  payload: RunPayload;
};

/** 处理单元时的上下文。 */
export type TaskRunCtx = {
  runId: string;
  projectId: string;
  profile: ResolvedProfile;
  payload: RunPayload;
  isCanceled: () => Promise<boolean>;
};

/** 单个单元的产出：用量、落库行数、非致命错误（如出处未定位）。 */
export type UnitOutcome = {
  usage: ChatUsage;
  produced: number;
  errors?: string[];
};

/** 预览描述：向用户展示「将发送什么」，不发起任何请求。 */
export type TaskDescriptor = {
  unitCount: number;
  unitLabel: string;
  totalChars: number;
  sampleText: string;
  note: string;
};

export type TaskDefinition = {
  type: string;
  label: string;
  scope: TaskScope;
  surface: TaskSurface;
  promptVersion: string;
  maxTokens: number;
  /** 校验输入，不合法抛 AnalysisError。 */
  validate(ctx: TaskSetupCtx): Promise<void>;
  /** 枚举待处理单元；返回空数组由运行器报错。 */
  listUnits(ctx: TaskSetupCtx): Promise<TaskUnit[]>;
  /** 处理单个单元并落库。 */
  runUnit(unit: TaskUnit, ctx: TaskRunCtx): Promise<UnitOutcome>;
  /** 预览「将发送什么」。 */
  describe(ctx: TaskSetupCtx): Promise<TaskDescriptor>;
};
