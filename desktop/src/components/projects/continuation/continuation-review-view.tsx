"use client";

import { useMemo, useState } from "react";
import Link from "@/compat/link";
import {
  ArrowRight,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import { notify } from "@/components/operation-prompt";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ISSUE_SEVERITY, ISSUE_STATUS, MEMORY_CATEGORY, type IssueStatus } from "@/lib/domain";
import type { ContinuityIssueView, DraftChapterView } from "@/lib/continuation-view";
import type { MemoryEntryView } from "@/lib/memory-view";
import type { ProposalView } from "@/lib/ai/types";
import { cn } from "@/lib/utils";

export function ContinuationReviewView({
  projectId,
  planId,
  drafts,
  issues,
  branchMemories,
  proposals,
  disabled,
  onRunCheck,
  onRunFullArcCheck,
  onRunDistillMemory,
  onFixAll,
  onFixIssue,
  onJumpToDraft,
  onRefresh,
}: {
  projectId: string;
  planId: string;
  drafts: DraftChapterView[];
  issues: ContinuityIssueView[];
  branchMemories: MemoryEntryView[];
  proposals: ProposalView[];
  disabled: boolean;
  onRunCheck: () => void;
  onRunFullArcCheck: () => void;
  onRunDistillMemory: () => void;
  onFixAll: () => void;
  onFixIssue: (draftId: string, issueId: string) => void;
  onJumpToDraft: (draftId: string) => void;
  onRefresh: () => void;
}) {
  const [acting, setActing] = useState<string | null>(null);
  const [expandedIssueIds, setExpandedIssueIds] = useState<Set<string>>(() => new Set());
  const [expandedSummaryIds, setExpandedSummaryIds] = useState<Set<string> | null>(null);
  const [showAllSummaries, setShowAllSummaries] = useState(false);
  const openIssues = useMemo(
    () => issues.filter((i) => i.status === "open" || i.status === "accepted"),
    [issues],
  );
  const errorIssues = useMemo(
    () => openIssues.filter((i) => i.severity === "error"),
    [openIssues],
  );
  const [selectedFilter, setFilter] = useState<"errors" | "all" | null>(null);
  const filter = selectedFilter ?? (errorIssues.length > 0 || openIssues.length > 8 ? "errors" : "all");
  const [showLimit, setShowLimit] = useState(12);

  const visibleIssues = useMemo(() => {
    const base =
      filter === "errors"
        ? issues.filter((i) => i.severity === "error" && i.status !== "ignored")
        : issues;
    return base;
  }, [filter, issues]);

  const arcSummaries = branchMemories.filter((m) => m.category === "summary");
  const otherBranchCount = branchMemories.length - arcSummaries.length;
  const pendingProposals = proposals.filter(
    (p) => p.state === "pending" || p.state === "conflicted",
  );
  const visibleSummaries = showAllSummaries ? arcSummaries : arcSummaries.slice(0, 6);

  function isSummaryExpanded(id: string, index: number) {
    if (expandedSummaryIds === null) return index === 0;
    return expandedSummaryIds.has(id);
  }

  function toggleSummary(id: string) {
    setExpandedSummaryIds((prev) => {
      const base = prev ?? new Set(arcSummaries[0] ? [arcSummaries[0].id] : []);
      const next = new Set(base);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function toggleIssue(id: string) {
    setExpandedIssueIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function draftLabel(draftId: string | null) {
    const d = drafts.find((item) => item.id === draftId);
    return d ? `第 ${d.chapterNumber ?? d.index} 章 · ${d.title || "（无标题）"}` : "来源草稿";
  }

  async function updateIssueStatus(issueId: string, status: IssueStatus) {
    setActing(issueId);
    try {
      const res = await fetch(`/api/projects/${projectId}/issues/${issueId}`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ status }),
      });
      if (!res.ok) {
        const data = (await res.json()) as { error?: string };
        throw new Error(data.error ?? "更新问题状态失败");
      }
      onRefresh();
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "更新问题状态失败");
    } finally {
      setActing(null);
    }
  }

  async function handleProposal(id: string, action: "accept" | "reject") {
    setActing(id);
    try {
      const res = await fetch(`/api/proposals/${id}/${action}`, { method: "POST" });
      if (!res.ok) {
        const data = (await res.json()) as { error?: string };
        throw new Error(data.error ?? "处理记忆提案失败");
      }
      onRefresh();
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "处理记忆提案失败");
    } finally {
      setActing(null);
    }
  }

  async function acceptAllPending() {
    setActing("accept-all");
    try {
      const res = await fetch(
        `/api/projects/${projectId}/proposals/accept-all?planId=${encodeURIComponent(planId)}`,
        { method: "POST" },
      );
      if (!res.ok) {
        const data = (await res.json()) as { error?: string };
        throw new Error(data.error ?? "批量采纳失败");
      }
      notify.success("已采纳全部无冲突记忆提案");
      onRefresh();
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "批量采纳失败");
    } finally {
      setActing(null);
    }
  }

  return (
    <div className="grid min-h-0 flex-1 grid-cols-1 gap-4 lg:grid-cols-12">
      {/* Left: Focused Continuity Review */}
      <div className="flex min-h-0 flex-col overflow-hidden rounded-xl border bg-card lg:col-span-7">
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b px-4 py-3">
          <div className="flex items-center gap-2">
            <h2 className="text-sm font-semibold">硬伤审查</h2>
            <div className="flex rounded-md border bg-muted/40 p-0.5 text-xs">
              <button
                type="button"
                onClick={() => setFilter("errors")}
                className={cn(
                  "cursor-pointer rounded px-2 py-0.5 transition-colors",
                  filter === "errors"
                    ? "bg-background font-medium text-foreground shadow-2xs"
                    : "text-muted-foreground hover:text-foreground",
                )}
              >
                严重矛盾 {errorIssues.length}
              </button>
              <button
                type="button"
                onClick={() => setFilter("all")}
                className={cn(
                  "cursor-pointer rounded px-2 py-0.5 transition-colors",
                  filter === "all"
                    ? "bg-background font-medium text-foreground shadow-2xs"
                    : "text-muted-foreground hover:text-foreground",
                )}
              >
                全部提示 {openIssues.length}
              </button>
            </div>
          </div>

          <div className="flex items-center gap-1.5">
            {errorIssues.length > 0 && (
              <Button size="sm" className="h-7 px-2.5 text-xs" disabled={disabled || Boolean(acting)} onClick={onFixAll}>
                <Sparkles className="size-3.5" />
                AI 修订严重矛盾（{errorIssues.length}）
              </Button>
            )}
            {drafts.length >= 2 ? (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="outline" size="sm" className="h-7 px-2.5 text-xs" disabled={disabled}>
                    <RefreshCw className="size-3.5" />
                    重新体检
                    <ChevronDown className="size-3 opacity-60" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onSelect={onRunCheck}>
                    <RefreshCw className="size-4" />
                    批量轻量复检
                  </DropdownMenuItem>
                  <DropdownMenuItem onSelect={onRunFullArcCheck}>
                    <ShieldCheck className="size-4" />
                    全篇通查（因果与伏笔）
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            ) : (
              <Button
                variant="outline"
                size="sm"
                className="h-7 px-2.5 text-xs"
                disabled={disabled || drafts.length === 0}
                onClick={onRunCheck}
              >
                <RefreshCw className="size-3.5" />
                重新体检
              </Button>
            )}
          </div>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto p-4">
          {visibleIssues.length === 0 ? (
            <div className="flex flex-col items-center justify-center gap-2 rounded-lg border border-dashed py-10 text-center">
              <CheckCircle2 className="size-6 text-success" />
              <p className="text-sm font-medium">
                {drafts.length === 0
                  ? "生成草稿后将在此展示审查结果"
                  : filter === "errors"
                    ? "未发现严重事实矛盾"
                    : "暂无待处理问题"}
              </p>
              {filter === "errors" && openIssues.length > 0 && (
                <Button
                  variant="ghost"
                  size="sm"
                  className="text-xs text-muted-foreground"
                  onClick={() => setFilter("all")}
                >
                  另有 {openIssues.length} 条轻微提示，点击按需查看
                </Button>
              )}
            </div>
          ) : (
            <div className="space-y-2">
              {visibleIssues.slice(0, showLimit).map((issue) => {
                const isResolved = issue.status === "resolved" || issue.status === "ignored";
                const isError = issue.severity === "error";
                const isExpanded = expandedIssueIds.has(issue.id);
                const hasMore = issue.evidence.length > 0 || issue.description.length > 90;
                return (
                  <article
                    key={issue.id}
                    className={cn(
                      "space-y-2 rounded-lg border bg-background p-3",
                      isResolved && "opacity-55",
                      !isResolved && isError && "border-destructive/40",
                    )}
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-1.5 text-xs">
                        <span className="font-semibold">{draftLabel(issue.draftId)}</span>
                        <Badge
                          variant="outline"
                          className={
                            isError
                              ? "border-destructive/40 bg-destructive/10 text-destructive"
                              : "border-warning/40 bg-warning/10 text-warning"
                          }
                        >
                          {ISSUE_SEVERITY[issue.severity] ?? issue.severity} · {issue.category}
                        </Badge>
                        {isResolved && (
                          <Badge variant="secondary">
                            {ISSUE_STATUS[issue.status] ?? issue.status}
                          </Badge>
                        )}
                      </div>
                      {!isResolved && (
                        <div className="flex shrink-0 items-center gap-0.5">
                          <Button
                            size="icon-sm"
                            variant="ghost"
                            title="标为已解决"
                            aria-label="标为已解决"
                            disabled={Boolean(acting)}
                            onClick={() => void updateIssueStatus(issue.id, "resolved")}
                          >
                            <Check className="size-3.5 text-muted-foreground" />
                          </Button>
                          <Button
                            size="icon-sm"
                            variant="ghost"
                            title="忽略"
                            aria-label="忽略"
                            disabled={Boolean(acting)}
                            onClick={() => void updateIssueStatus(issue.id, "ignored")}
                          >
                            <X className="size-3.5 text-muted-foreground" />
                          </Button>
                        </div>
                      )}
                    </div>

                    <p
                      className={cn(
                        "text-xs leading-relaxed text-foreground",
                        !isExpanded && "line-clamp-2",
                      )}
                    >
                      {issue.description}
                    </p>

                    {isExpanded && issue.evidence.length > 0 && (
                      <div className="space-y-1 border-l-2 border-border pl-2.5 text-xs text-muted-foreground">
                        {issue.evidence.slice(0, 3).map((ev, i) => (
                          <div key={i} className="leading-relaxed">
                            {ev.kind === "memory" && ev.entryId ? (
                              <Link
                                href={`/projects/${projectId}/memory?entry=${encodeURIComponent(ev.entryId)}`}
                                className="text-primary underline-offset-2 hover:underline"
                              >
                                {ev.excerpt || "查看关联记忆条目"}
                              </Link>
                            ) : (
                              <span>{ev.excerpt}</span>
                            )}
                          </div>
                        ))}
                      </div>
                    )}

                    <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                      {!isResolved && issue.draftId && (
                        <>
                          <Button
                            size="sm"
                            variant={isError ? "default" : "secondary"}
                            className="h-6 px-2 text-xs"
                            disabled={disabled || Boolean(acting)}
                            onClick={() => onFixIssue(issue.draftId!, issue.id)}
                          >
                            AI 修订本章
                          </Button>
                          <Button
                            size="sm"
                            variant="ghost"
                            className="h-6 px-2 text-xs text-muted-foreground"
                            onClick={() => onJumpToDraft(issue.draftId!)}
                          >
                            去正文手改
                          </Button>
                        </>
                      )}
                      {hasMore && (
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          className="ml-auto h-6 px-2 text-[11px] text-muted-foreground"
                          onClick={() => toggleIssue(issue.id)}
                        >
                          {isExpanded ? "收起详情" : issue.evidence.length > 0 ? `查看证据 (${issue.evidence.length})` : "展开全文"}
                        </Button>
                      )}
                    </div>
                  </article>
                );
              })}

              {visibleIssues.length > showLimit && (
                <Button
                  variant="outline"
                  size="sm"
                  className="w-full text-xs"
                  onClick={() => setShowLimit((n) => n + 20)}
                >
                  展开更多（还有 {visibleIssues.length - showLimit} 条）
                </Button>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Right: Rolling Arc Summary & Pending Proposals */}
      <div className="flex min-h-0 flex-col overflow-hidden rounded-xl border bg-card lg:col-span-5">
        <div className="flex shrink-0 items-center justify-between gap-2 border-b px-4 py-3">
          <div className="flex items-center gap-2">
            <h2 className="text-sm font-semibold">卷摘要与记忆沉淀</h2>
            {arcSummaries.length > 0 && (
              <Badge variant="secondary" className="font-mono text-[11px]">
                {arcSummaries.length} 轮
              </Badge>
            )}
          </div>
          <Button
            variant="outline"
            size="sm"
            className="h-7 px-2.5 text-xs"
            disabled={disabled || drafts.length === 0}
            onClick={onRunDistillMemory}
          >
            立即沉淀本轮
          </Button>
        </div>

        <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
          {/* Rolling Arc Summaries: Latest 1 expanded, earlier rounds collapsed */}
          <div className="space-y-2">
            {arcSummaries.length === 0 ? (
              <div className="rounded-lg border border-dashed p-3.5 text-xs text-muted-foreground">
                每轮续写结束后会自动生成约 250 字的卷摘要，用于长篇上下文记忆。
              </div>
            ) : (
              <>
                {visibleSummaries.map((item, idx) => {
                  const expanded = isSummaryExpanded(item.id, idx);
                  const chars = item.content.replace(/\s+/g, "").length;
                  return (
                    <div key={item.id} className="overflow-hidden rounded-lg border bg-background">
                      <button
                        type="button"
                        aria-expanded={expanded}
                        onClick={() => toggleSummary(item.id)}
                        className="flex w-full cursor-pointer items-center justify-between gap-2 px-3 py-2 text-left text-xs hover:bg-muted/30"
                      >
                        <div className="flex min-w-0 items-center gap-1.5">
                          {expanded ? (
                            <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
                          ) : (
                            <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
                          )}
                          <span className="truncate font-semibold">{item.title}</span>
                          {idx === 0 && (
                            <Badge variant="outline" className="h-4 px-1 text-[10px] text-primary">
                              最新
                            </Badge>
                          )}
                        </div>
                        <span className="shrink-0 font-mono text-[11px] text-muted-foreground">
                          ~{chars} 字
                        </span>
                      </button>
                      {expanded && (
                        <p className="border-t px-3 py-2.5 text-xs leading-relaxed text-muted-foreground">
                          {item.content}
                        </p>
                      )}
                    </div>
                  );
                })}
                {arcSummaries.length > 6 && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="h-7 w-full text-xs text-muted-foreground"
                    onClick={() => setShowAllSummaries((v) => !v)}
                  >
                    {showAllSummaries
                      ? "仅看最近 6 轮"
                      : `查看更早卷摘要（共 ${arcSummaries.length} 轮）`}
                  </Button>
                )}
              </>
            )}
          </div>

          {/* Pending Memory Proposals (Only shown when there are pending items) */}
          {pendingProposals.length > 0 && (
            <div className="space-y-2 border-t pt-3">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold">
                  待审阅记忆变化（{pendingProposals.length}）
                </span>
                <Button
                  size="sm"
                  variant="outline"
                  className="h-7 px-2 text-xs"
                  disabled={Boolean(acting)}
                  onClick={() => void acceptAllPending()}
                >
                  <Check className="size-3" />
                  全部采纳
                </Button>
              </div>
              <div className="space-y-2">
                {pendingProposals.map((p) => (
                  <div key={p.id} className="space-y-1.5 rounded-lg border bg-background p-3 text-xs">
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <Badge variant="secondary" className="shrink-0 text-[11px]">
                          {MEMORY_CATEGORY[p.category as keyof typeof MEMORY_CATEGORY] ?? p.category}
                        </Badge>
                        <span className="truncate font-medium">{p.title}</span>
                      </div>
                      <div className="flex shrink-0 gap-1">
                        <Button
                          size="sm"
                          variant="outline"
                          className="h-6 px-2 text-[11px]"
                          disabled={Boolean(acting)}
                          onClick={() => void handleProposal(p.id, "accept")}
                        >
                          采纳
                        </Button>
                        <Button
                          size="sm"
                          variant="ghost"
                          className="h-6 px-2 text-[11px] text-muted-foreground"
                          disabled={Boolean(acting)}
                          onClick={() => void handleProposal(p.id, "reject")}
                        >
                          忽略
                        </Button>
                      </div>
                    </div>
                    <p className="text-muted-foreground">{p.content}</p>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>

        {/* Fixed Footer Link to Story Memory */}
        <div className="flex shrink-0 items-center justify-between border-t bg-muted/20 px-4 py-2.5 text-xs">
          <span className="text-muted-foreground">
            本分支已沉淀 <strong className="text-foreground">{otherBranchCount}</strong> 条核心记忆
          </span>
          <Link
            href={`/projects/${projectId}/memory`}
            className="inline-flex items-center gap-1 font-medium text-primary underline-offset-2 hover:underline"
          >
            在故事记忆中管理
            <ArrowRight className="size-3.5" />
          </Link>
        </div>
      </div>
    </div>
  );
}
