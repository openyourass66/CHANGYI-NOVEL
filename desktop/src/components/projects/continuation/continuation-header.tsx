"use client";

import { Link } from "react-router-dom";
import {
  BookOpen,
  Check,
  ChevronsUpDown,
  Compass,
  ExternalLink,
  History,
  Loader2,
  Play,
  Plus,
  Save,
  SlidersHorizontal,
  Sparkles,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ProjectFork, type ForkOrigin } from "@/components/projects/project-fork";
import type { ChapterSummary } from "@/lib/chapters-view";
import type { ContinuationPlanView, PlanStatus } from "@/lib/continuation-view";
import { cn } from "@/lib/utils";

export type WorkbenchSubTab = "drafts" | "outline" | "review";

function planStatusDot(status: PlanStatus) {
  if (status === "done") return "bg-emerald-500";
  if (status === "active") return "bg-primary";
  return "bg-muted-foreground/50";
}

function planStatusShortLabel(status: PlanStatus) {
  if (status === "done") return "已完结";
  if (status === "active") return "进行中";
  return "候选";
}

export function ContinuationHeader({
  projectId,
  projectName,
  origin,
  chapters,
  lastNumber,
  plans,
  selectedPlan,
  historyCount,
  showHistory,
  onToggleHistory,
  onSelectPlan,
  onNewDirection,
  onGenerateDirections,
  hasProfile,
  subTab,
  onSubTabChange,
  draftCount,
  outlineCount,
  errorIssueCount,
  totalOpenIssueCount,
  savingWork,
  savedWorkId,
  onSaveWork,
  onOpenSettings,
  onStartAutoContinue,
  hasPendingMigration = false,
  disabled,
}: {
  projectId: string;
  projectName: string;
  origin?: ForkOrigin;
  chapters: ChapterSummary[];
  lastNumber: number;
  plans: ContinuationPlanView[];
  selectedPlan: ContinuationPlanView | null;
  historyCount: number;
  showHistory: boolean;
  onToggleHistory: () => void;
  onSelectPlan: (planId: string) => void;
  onNewDirection: () => void;
  onGenerateDirections: () => void;
  hasProfile: boolean;
  subTab: WorkbenchSubTab;
  onSubTabChange: (tab: WorkbenchSubTab) => void;
  draftCount: number;
  outlineCount: number;
  errorIssueCount: number;
  totalOpenIssueCount: number;
  savingWork: boolean;
  savedWorkId: string | null;
  onSaveWork: () => void;
  onOpenSettings: () => void;
  onStartAutoContinue: () => void;
  hasPendingMigration?: boolean;
  disabled: boolean;
}) {
  const activePlans = plans.filter((p) => !p.isBranch);
  const subtitle = origin
    ? `分支自《${origin.sourceProjectName}》第 ${origin.ordinal} 章 · 续写第 ${lastNumber + 1} 章起`
    : lastNumber > 0
      ? `从第 ${lastNumber + 1} 章续写`
      : "从第 1 章开始创作";

  return (
    <div className="space-y-3 border-b pb-3">
      {/* Row 1: Breadcrumb Title + Rich Direction Switcher + Primary Controls */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <h1 className="max-w-xs truncate text-lg font-semibold tracking-tight text-foreground">
              {projectName}
            </h1>

            <span className="select-none text-base font-light text-muted-foreground/40" aria-hidden="true">
              /
            </span>

            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <button
                  type="button"
                  disabled={disabled}
                  aria-label="选择当前方向"
                  className={cn(
                    "group inline-flex h-8 max-w-full cursor-pointer items-center gap-2 rounded-lg border border-border/75 bg-muted/40 px-2.5 text-left text-xs transition-all",
                    "hover:border-border hover:bg-accent/70 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1",
                    "disabled:pointer-events-none disabled:opacity-50",
                  )}
                >
                  {selectedPlan ? (
                    <>
                      <span
                        className={cn(
                          "size-2 shrink-0 rounded-full ring-2 ring-background",
                          planStatusDot(selectedPlan.status),
                        )}
                        aria-hidden="true"
                      />
                      <span className="max-w-44 truncate font-medium text-foreground sm:max-w-56">
                        {selectedPlan.isBranch ? `[历史] ${selectedPlan.direction}` : selectedPlan.direction}
                      </span>
                      <span className="hidden shrink-0 rounded-md bg-background/80 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground ring-1 ring-border/50 sm:inline-block">
                        {selectedPlan.status === "done"
                          ? "已完结"
                          : `${selectedPlan.draftCount} 章`}
                      </span>
                    </>
                  ) : (
                    <>
                      <Compass className="size-3.5 shrink-0 text-muted-foreground" />
                      <span className="font-medium text-muted-foreground">选择或新建方向</span>
                    </>
                  )}
                  <ChevronsUpDown className="size-3.5 shrink-0 text-muted-foreground/70 transition-colors group-hover:text-foreground" />
                </button>
              </DropdownMenuTrigger>

              <DropdownMenuContent align="start" sideOffset={6} className="w-80 p-1.5">
                <DropdownMenuLabel className="flex items-center justify-between px-2 py-1.5 text-[11px] font-medium text-muted-foreground">
                  <span>续写方向</span>
                  <span className="font-mono">{activePlans.length} 个</span>
                </DropdownMenuLabel>

                {activePlans.length === 0 ? (
                  <div className="px-2.5 py-3 text-center text-xs text-muted-foreground">
                    暂无续写方向，点击下方新建或让 AI 推荐
                  </div>
                ) : (
                  <div className="max-h-64 space-y-0.5 overflow-y-auto">
                    {activePlans.map((plan) => {
                      const isSelected = selectedPlan?.id === plan.id;
                      const pendingGoals = plan.arcProgress?.pendingGoals?.length ?? 0;
                      const dirItemsCount = plan.directionItems?.length ?? 0;
                      return (
                        <DropdownMenuItem
                          key={plan.id}
                          onSelect={() => onSelectPlan(plan.id)}
                          className={cn(
                            "flex cursor-pointer items-start gap-2.5 rounded-md px-2.5 py-2",
                            isSelected && "bg-accent/70",
                          )}
                        >
                          <span
                            className={cn(
                              "mt-1.5 size-2 shrink-0 rounded-full",
                              planStatusDot(plan.status),
                            )}
                            aria-hidden="true"
                          />
                          <div className="min-w-0 flex-1 space-y-0.5">
                            <div className="flex items-center justify-between gap-2">
                              <span className="truncate text-xs font-medium text-foreground">
                                {plan.direction}
                              </span>
                              {isSelected && (
                                <Check className="size-3.5 shrink-0 text-primary" />
                              )}
                            </div>
                            <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-muted-foreground">
                              <span>{planStatusShortLabel(plan.status)}</span>
                              <span aria-hidden="true">·</span>
                              <span className="font-mono">{plan.draftCount} 章正文</span>
                              {dirItemsCount > 0 && (
                                <>
                                  <span aria-hidden="true">·</span>
                                  <span>{dirItemsCount} 条方向</span>
                                </>
                              )}
                              {pendingGoals > 0 && plan.status !== "done" && (
                                <>
                                  <span aria-hidden="true">·</span>
                                  <span className="text-amber-600 dark:text-amber-400">
                                    待完成 {pendingGoals} 项
                                  </span>
                                </>
                              )}
                            </div>
                          </div>
                        </DropdownMenuItem>
                      );
                    })}
                  </div>
                )}

                {selectedPlan?.isBranch && (
                  <>
                    <DropdownMenuSeparator />
                    <DropdownMenuLabel className="px-2 py-1 text-[11px] font-medium text-muted-foreground">
                      当前查看的历史分支
                    </DropdownMenuLabel>
                    <DropdownMenuItem
                      onSelect={() => onSelectPlan(selectedPlan.id)}
                      className="flex items-center justify-between gap-2 rounded-md bg-accent/50 px-2.5 py-2 text-xs"
                    >
                      <span className="truncate font-medium">{selectedPlan.direction}</span>
                      <Badge variant="secondary" className="shrink-0 text-[10px]">
                        历史分支
                      </Badge>
                    </DropdownMenuItem>
                  </>
                )}

                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={onNewDirection} className="cursor-pointer text-xs">
                  <Plus className="size-3.5" />
                  新建自定义方向
                </DropdownMenuItem>
                <DropdownMenuItem
                  disabled={!hasProfile}
                  onSelect={onGenerateDirections}
                  className="cursor-pointer text-xs"
                >
                  <Sparkles className="size-3.5" />
                  AI 推荐候选方向
                </DropdownMenuItem>
                {historyCount > 0 && (
                  <>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem onSelect={onToggleHistory} className="cursor-pointer text-xs">
                      <History className="size-3.5" />
                      {showHistory ? "收起历史分支" : `查看历史分支（${historyCount}）`}
                    </DropdownMenuItem>
                  </>
                )}
                {origin?.sourceExists && (
                  <>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem asChild className="cursor-pointer text-xs">
                      <Link to={`/projects/${origin.sourceProjectId}/continuation`}>
                        <ExternalLink className="size-3.5" />
                        查看原项目
                      </Link>
                    </DropdownMenuItem>
                  </>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
          <p className="text-xs text-muted-foreground">{subtitle}</p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {!origin && chapters.length >= 2 && (
            <ProjectFork
              projectId={projectId}
              chapters={chapters}
              origin={origin}
              disabled={disabled}
            />
          )}
          <Button
            variant="outline"
            size="sm"
            onClick={onOpenSettings}
            aria-label="打开创作设置"
            className="relative"
          >
            <SlidersHorizontal className="size-3.5" />
            创作设置
            {hasPendingMigration && (
              <span
                className="ml-0.5 size-1.5 rounded-full bg-amber-500"
                title="有旧版红线或蓝图可预览拆分迁移"
              />
            )}
          </Button>
          {savedWorkId && (
            <Button asChild variant="outline" size="sm">
              <Link to={`/works/${savedWorkId}`}>
                <BookOpen className="size-3.5" />
                打开作品
              </Link>
            </Button>
          )}
          <Button
            variant="outline"
            size="sm"
            disabled={disabled || !selectedPlan || draftCount === 0 || savingWork}
            onClick={onSaveWork}
          >
            {savingWork ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
            {savedWorkId ? "保存新增章节" : "保存到作品库"}
          </Button>
          <Button
            size="sm"
            disabled={disabled || !selectedPlan || !hasProfile}
            onClick={onStartAutoContinue}
          >
            <Play className="size-3.5" />
            {draftCount > 0 ? "继续续写" : "开始自动续写"}
          </Button>
        </div>
      </div>

      {/* Row 2: Clean 3-Tab View Switcher */}
      <div
        className="flex items-center gap-6 text-sm"
        role="tablist"
        aria-label="续写工作区视角"
      >
        <button
          type="button"
          role="tab"
          aria-selected={subTab === "drafts"}
          onClick={() => onSubTabChange("drafts")}
          className={cn(
            "cursor-pointer border-b-2 pb-1.5 transition-colors",
            subTab === "drafts"
              ? "border-primary font-semibold text-foreground"
              : "border-transparent text-muted-foreground hover:text-foreground",
          )}
        >
          正文草稿{" "}
          <span className="font-mono text-xs opacity-70">
            {outlineCount > 0 ? `${draftCount}/${outlineCount}` : `${draftCount}`}
          </span>
        </button>

        <button
          type="button"
          role="tab"
          aria-selected={subTab === "outline"}
          onClick={() => onSubTabChange("outline")}
          className={cn(
            "cursor-pointer border-b-2 pb-1.5 transition-colors",
            subTab === "outline"
              ? "border-primary font-semibold text-foreground"
              : "border-transparent text-muted-foreground hover:text-foreground",
          )}
        >
          章纲与进度 <span className="font-mono text-xs opacity-70">{outlineCount}章</span>
        </button>

        <button
          type="button"
          role="tab"
          aria-selected={subTab === "review"}
          onClick={() => onSubTabChange("review")}
          className={cn(
            "flex cursor-pointer items-center gap-1.5 border-b-2 pb-1.5 transition-colors",
            subTab === "review"
              ? "border-primary font-semibold text-foreground"
              : "border-transparent text-muted-foreground hover:text-foreground",
          )}
        >
          审查与记忆
          {errorIssueCount > 0 ? (
            <span
              className="rounded-full bg-destructive/15 px-1.5 py-0.5 font-mono text-[11px] leading-none text-destructive"
              title={`${errorIssueCount} 处严重矛盾`}
            >
              {errorIssueCount}
            </span>
          ) : totalOpenIssueCount > 0 ? (
            <span
              className="font-mono text-xs text-muted-foreground"
              title={`${totalOpenIssueCount} 条轻微提示`}
            >
              ({totalOpenIssueCount})
            </span>
          ) : null}
        </button>
      </div>
    </div>
  );
}
