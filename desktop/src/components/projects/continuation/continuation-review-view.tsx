"use client";

import { useState } from "react";
import Link from "@/compat/link";
import { Check, RefreshCw, ShieldCheck, Sparkles } from "lucide-react";
import { notify } from "@/components/operation-prompt";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ISSUE_SEVERITY, ISSUE_STATUS, MEMORY_CATEGORY, type IssueStatus } from "@/lib/domain";
import type { ContinuityIssueView, DraftChapterView } from "@/lib/continuation-view";
import type { MemoryEntryView } from "@/lib/memory-view";
import type { ProposalView } from "@/lib/ai/types";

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

  const openIssues = issues.filter((i) => i.status === "open" || i.status === "accepted");
  const errorIssues = openIssues.filter((i) => i.severity === "error");
  const arcSummaries = branchMemories.filter((m) => m.category === "summary");
  const otherBranchMemories = branchMemories.filter((m) => m.category !== "summary");
  const pendingProposals = proposals.filter((p) => p.state === "pending" || p.state === "conflicted");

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
      notify.success("已采纳本方向全部无冲突记忆提案");
      onRefresh();
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "批量采纳失败");
    } finally {
      setActing(null);
    }
  }

  return (
    <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
      {/* Left: Continuity Issues */}
      <div className="space-y-4 rounded-xl border bg-card p-4 sm:p-5 lg:col-span-7">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-base font-semibold">批量轻量硬伤审查</h2>
            <p className="mt-0.5 text-xs text-muted-foreground">
              只标明确事实/设定/人物认知冲突，默认仅自动修严重硬伤（error），轻微提示由你按需决定。
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {openIssues.length > 0 && (
              <Button size="sm" disabled={disabled || Boolean(acting)} onClick={onFixAll}>
                <Sparkles className="size-3.5" />
                AI 修订全部（{errorIssues.length > 0 ? `${errorIssues.length} 处严重` : `${openIssues.length} 处`}）
              </Button>
            )}
            <Button
              variant="outline"
              size="sm"
              disabled={disabled || drafts.length === 0}
              onClick={onRunCheck}
            >
              <RefreshCw className="size-3.5" />
              重新体检
            </Button>
            {drafts.length >= 2 && (
              <Button
                variant="outline"
                size="sm"
                disabled={disabled}
                onClick={onRunFullArcCheck}
              >
                <ShieldCheck className="size-3.5" />
                全篇通查
              </Button>
            )}
          </div>
        </div>

        {issues.length === 0 ? (
          <div className="rounded-lg border border-dashed py-10 text-center text-xs text-muted-foreground">
            {drafts.length === 0
              ? "生成草稿后，系统会在此展示连续性硬伤审查结果。"
              : "当前方向暂未发现待处理的连续性矛盾。"}
          </div>
        ) : (
          <div className="space-y-3">
            {issues.map((issue) => {
              const isResolved = issue.status === "resolved" || issue.status === "ignored";
              const isError = issue.severity === "error";
              return (
                <article
                  key={issue.id}
                  className={
                    isResolved
                      ? "space-y-2.5 rounded-lg border bg-background/50 p-4 opacity-55"
                      : isError
                        ? "space-y-2.5 rounded-lg border border-destructive/40 bg-background p-4"
                        : "space-y-2.5 rounded-lg border bg-background p-4"
                  }
                >
                  <div className="flex flex-wrap items-center gap-2 text-xs">
                    <span className="text-sm font-semibold">{draftLabel(issue.draftId)}</span>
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
                    <Badge variant="secondary">
                      {ISSUE_STATUS[issue.status] ?? issue.status}
                    </Badge>
                  </div>

                  <p className="text-sm leading-relaxed">{issue.description}</p>

                  {issue.evidence.length > 0 && (
                    <div className="space-y-1 border-l-2 border-border pl-3 text-xs text-muted-foreground">
                      {issue.evidence.slice(0, 3).map((ev, i) => (
                        <div key={i}>
                          {ev.kind === "memory" && ev.entryId ? (
                            <span>
                              <strong className="text-foreground">记忆依据：</strong>
                              <Link
                                href={`/projects/${projectId}/memory?entry=${encodeURIComponent(ev.entryId)}`}
                                className="text-primary underline-offset-2 hover:underline"
                              >
                                {ev.excerpt || "查看关联记忆条目"}
                              </Link>
                            </span>
                          ) : (
                            <span>
                              <strong className="text-foreground">
                                {ev.kind === "draft" ? "草稿原句：" : "原文依据："}
                              </strong>
                              {ev.excerpt}
                            </span>
                          )}
                        </div>
                      ))}
                    </div>
                  )}

                  {!isResolved && (
                    <div className="flex flex-wrap gap-2 pt-1">
                      {issue.draftId && (
                        <Button
                          size="sm"
                          variant={isError ? "default" : "secondary"}
                          className="h-7 px-2.5 text-xs"
                          disabled={disabled || Boolean(acting)}
                          onClick={() => onFixIssue(issue.draftId!, issue.id)}
                        >
                          AI 修订本章
                        </Button>
                      )}
                      {issue.draftId && (
                        <Button
                          size="sm"
                          variant="outline"
                          className="h-7 px-2.5 text-xs"
                          onClick={() => onJumpToDraft(issue.draftId!)}
                        >
                          去正文手改
                        </Button>
                      )}
                      <Button
                        size="sm"
                        variant="outline"
                        className="h-7 px-2.5 text-xs"
                        disabled={Boolean(acting)}
                        onClick={() => void updateIssueStatus(issue.id, "resolved")}
                      >
                        标为已解决
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        className="h-7 px-2.5 text-xs text-muted-foreground"
                        disabled={Boolean(acting)}
                        onClick={() => void updateIssueStatus(issue.id, "ignored")}
                      >
                        忽略
                      </Button>
                    </div>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </div>

      {/* Right: Rolling Arc Summaries & Branch Memory Increments */}
      <div className="space-y-4 rounded-xl border bg-card p-4 sm:p-5 lg:col-span-5">
        <div className="flex items-center justify-between gap-2">
          <div>
            <h2 className="text-base font-semibold">滚动卷摘要与本轮记忆沉淀</h2>
            <p className="mt-0.5 text-xs text-muted-foreground">
              每轮仅 1 次批量总结，写到上百章也不遗忘、不膨胀。
            </p>
          </div>
          <Button
            variant="secondary"
            size="sm"
            className="shrink-0 text-xs"
            disabled={disabled || drafts.length === 0}
            onClick={onRunDistillMemory}
          >
            立即沉淀本轮
          </Button>
        </div>

        {/* Rolling Arc Summaries */}
        <div className="space-y-2">
          <div className="text-xs font-semibold text-muted-foreground">
            本方向卷摘要（{arcSummaries.length}）
          </div>
          {arcSummaries.length === 0 ? (
            <div className="rounded-lg border border-dashed p-3.5 text-xs text-muted-foreground">
              每轮续写收尾后，系统会自动浓缩生成 ~250 字的卷摘要并固定于此。
            </div>
          ) : (
            arcSummaries.map((item) => (
              <div key={item.id} className="space-y-1.5 rounded-lg border bg-background p-3.5">
                <div className="flex items-center justify-between gap-2 text-xs">
                  <span className="font-semibold">{item.title}</span>
                  <span className="text-muted-foreground">
                    ~{item.content.replace(/\s+/g, "").length} 字
                  </span>
                </div>
                <p className="text-xs leading-relaxed text-muted-foreground">{item.content}</p>
              </div>
            ))
          )}
        </div>

        {/* Pending Memory Proposals */}
        {pendingProposals.length > 0 && (
          <div className="space-y-2 border-t pt-3">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-semibold text-muted-foreground">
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
            <div className="max-h-60 space-y-2 overflow-y-auto">
              {pendingProposals.map((p) => (
                <div key={p.id} className="space-y-1.5 rounded-lg border bg-background p-3 text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5">
                      <Badge variant="secondary" className="text-[11px]">
                        {MEMORY_CATEGORY[p.category as keyof typeof MEMORY_CATEGORY] ?? p.category}
                      </Badge>
                      <span className="font-medium">{p.title}</span>
                    </div>
                    <div className="flex gap-1">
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

        {/* Latest Branch Memory Increments */}
        <div className="space-y-2 border-t pt-3">
          <div className="flex items-center justify-between text-xs">
            <span className="font-semibold text-muted-foreground">
              本分支已沉淀记忆（{otherBranchMemories.length}）
            </span>
            <Link
              href={`/projects/${projectId}/memory`}
              className="text-primary underline-offset-2 hover:underline"
            >
              打开故事记忆 →
            </Link>
          </div>
          {otherBranchMemories.length === 0 ? (
            <p className="text-xs text-muted-foreground">暂无本分支新增的人物/时间线/悬念记录。</p>
          ) : (
            <div className="max-h-64 space-y-2 overflow-y-auto">
              {otherBranchMemories.slice(0, 8).map((m) => (
                <div key={m.id} className="space-y-1 rounded-lg border bg-background p-3 text-xs">
                  <div className="flex items-center gap-1.5">
                    <span className="rounded bg-secondary px-1.5 py-0.5 text-[11px]">
                      {MEMORY_CATEGORY[m.category as keyof typeof MEMORY_CATEGORY] ?? m.category}
                    </span>
                    <span className="font-medium">{m.title}</span>
                  </div>
                  <p className="line-clamp-2 text-muted-foreground">{m.content}</p>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
