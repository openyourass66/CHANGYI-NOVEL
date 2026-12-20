import type { AutomaticContinuationProgress } from "@/lib/continuation-view";

export type Workflow = AutomaticContinuationProgress & {
  projectId: string;
  projectName: string;
  kind: string;
  workId?: string;
  error?: string;
  notified: number;
  sound: boolean;
  updatedAt?: string;
};

export const taskLabels: Record<string, string> = {
  "chapter-extract": "逐章理解",
  "range-understanding": "范围理解",
  "targeted-understanding": "针对性理解",
  "book-synthesis": "全书统合",
  "style-sample": "抽样生成文风指南",
  outline: "生成章纲",
  draft: "生成草稿",
  "continuity-check": "连贯性与硬要求核查",
  "continuity-fix": "修订严重冲突",
  "draft-memory": "更新记忆与进度",
  "full-arc-check": "全篇通查",
  direction: "确定续写方向",
};
export const continuationStages = ["direction", "outline", "draft", "continuity-check", "continuity-fix", "draft-memory"];

export function workflowProgress(workflow: AutomaticContinuationProgress & { kind: string }) {
  const steps = workflow.steps ?? [];
  const hasFullArc =
    workflow.currentTask === "full-arc-check" ||
    steps.some((step) => step.taskType === "full-arc-check");
  const continueStages = hasFullArc
    ? [...continuationStages, "full-arc-check"]
    : continuationStages;
  const stages = workflow.kind === "continue" ? continueStages : steps.length ? steps.map((step) => step.taskType) : [workflow.currentTask ?? ""];
  const currentTask = workflow.currentTask;
  const currentIndex = Math.max(0, stages.indexOf(currentTask ?? ""));
  const run = workflow.run?.taskType === currentTask ? workflow.run : null;
  const total = Math.max(0, run?.progress.unitsTotal ?? 0);
  const done = Math.max(0, Math.min(total, run?.progress.unitsDone ?? 0));
  const finished = workflow.status === "done";
  const saving = workflow.kind === "continue" && workflow.status === "running" && steps.length > 0 && (workflow.step ?? 0) >= steps.length;
  const completed = finished || saving ? stages.length : currentIndex;
  const fraction = total > 0 ? done / total : 0;
  const percent = finished ? 100 : Math.min(99, Math.floor(((completed + fraction) / stages.length) * 100));
  return { currentTask, currentIndex, stages, total, done, completed, percent, saving, indeterminate: !total };
}
