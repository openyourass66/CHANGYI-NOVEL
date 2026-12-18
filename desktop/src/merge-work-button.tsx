import { useState } from "react";
import { Link } from "react-router-dom";
import { BookPlus, Check, FolderGit2, FolderOpen, Loader2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle } from "@/components/ui/alert-dialog";
import { notify } from "@/components/operation-prompt";
import { api } from "./bridge";
import type { Work } from "./works";

export function MergeWorkButton({ work }: { work: Work }) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [merged, setMerged] = useState(Boolean(work.mergedAt));
  const [forkedProjectId, setForkedProjectId] = useState<string | null>(
    work.isBranch ? (work.mergedProjectId ?? null) : null,
  );
  const [forkName, setForkName] = useState(work.title);
  const [conflicts, setConflicts] = useState(0);

  async function merge() {
    setOpen(false); setBusy(true);
    try {
      const result = await api<{ merge: { chapterCount: number; memoryAdded: number; memoryConflicts: number; memorySkipped: number }; alreadyMerged: boolean }>(`/api/works/${work.id}/merge`, "POST", { confirmed: true });
      setMerged(true); setConflicts(result.merge.memoryConflicts);
      notify.success(result.alreadyMerged ? "这部作品已经并入所属项目，无需重复操作。" : `已将 ${result.merge.chapterCount} 章正文并入「${work.sourceProjectName}」，${result.merge.memoryAdded} 条记忆已加入故事记忆。`, { description: `${result.merge.memorySkipped ? `${result.merge.memorySkipped} 条已采纳、已忽略或重复的记忆未重复写入。` : ""}${result.merge.memoryConflicts ? `${result.merge.memoryConflicts} 条记忆与人工修改存在冲突，已保留待处理，请到故事记忆中裁决。` : "正文与记忆已同步保存。"}` });
    } catch (error) { notify.error(error instanceof Error ? error.message : String(error)); }
    finally { setBusy(false); }
  }

  async function forkToProject() {
    setOpen(false); setBusy(true);
    try {
      const result = await api<{ project: { id: string; name: string }; merge: { chapterCount: number; memoryAdded: number }; alreadyForked: boolean }>(
        `/api/works/${work.id}/fork-project`,
        "POST",
        { confirmed: true, name: forkName.trim() || work.title },
      );
      setForkedProjectId(result.project.id);
      setMerged(true);
      notify.success(
        result.alreadyForked
          ? `已存在由本分支派生的新项目「${result.project.name}」。`
          : `已创建新项目「${result.project.name}」（共 ${result.merge.chapterCount} 章、${result.merge.memoryAdded} 条记忆）。`,
        { description: "原项目的所有章节与记忆保持原样，未作任何修改。" },
      );
    } catch (error) { notify.error(error instanceof Error ? error.message : String(error)); }
    finally { setBusy(false); }
  }

  if (work.isBranch) {
    if (forkedProjectId) {
      return (
        <Button asChild variant="outline" size="sm">
          <Link to={`/projects/${forkedProjectId}`}>
            <FolderOpen className="size-4" />
            打开新项目
          </Link>
        </Button>
      );
    }
    return <>
      <Button
        variant="outline"
        size="sm"
        disabled={busy || !work.sourceProjectId}
        onClick={() => { setForkName(work.title); setOpen(true); }}
      >
        {busy ? <Loader2 className="size-4 animate-spin motion-reduce:animate-none" /> : <FolderGit2 className="size-4" />}
        {busy ? "正在创建…" : work.sourceProjectId ? "合并为新项目" : "原作已删除"}
      </Button>
      <AlertDialog open={open} onOpenChange={setOpen}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>将分支合并为独立新项目？</AlertDialogTitle>
            <AlertDialogDescription>
              将「{work.sourceProjectName}」第 1{work.startChapterNumber ? `–${work.startChapterNumber}` : ""} 章原著正文与本分支的 {work.chapterCount ?? work.chapters?.length ?? 0} 章新内容合并为一个独立新项目，并自动带入起点前的原著记忆与本分支创作记忆。原项目保持原样，不受任何影响。
            </AlertDialogDescription>
          </AlertDialogHeader>
          <div className="space-y-1.5 py-1">
            <Label htmlFor={`fork-name-${work.id}`}>新项目名称</Label>
            <Input
              id={`fork-name-${work.id}`}
              value={forkName}
              onChange={(e) => setForkName(e.target.value)}
              placeholder={work.title}
              maxLength={120}
            />
          </div>
          <AlertDialogFooter>
            <AlertDialogCancel>取消</AlertDialogCancel>
            <AlertDialogAction onClick={() => void forkToProject()}>确认创建新项目</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>;
  }

  const target = work.continuationScope === "fork_end" ? "分支项目" : "原作";
  return <>
    <Button
      variant="outline"
      size="sm"
      disabled={busy || merged || !work.sourceProjectId}
      onClick={() => setOpen(true)}
    >
      {busy ? <Loader2 className="size-4 animate-spin motion-reduce:animate-none" /> : merged ? <Check className="size-4" /> : <BookPlus className="size-4" />}
      {merged ? `已并入${target}` : busy ? "正在并入…" : work.sourceProjectId ? `一键并入${target}` : `${target}已删除`}
    </Button>
    {conflicts > 0 && work.sourceProjectId && <Link className="text-xs underline" to={`/projects/${work.sourceProjectId}/memory`}>查看记忆冲突</Link>}
    <AlertDialog open={open} onOpenChange={setOpen}><AlertDialogContent><AlertDialogHeader>
      <AlertDialogTitle>确认并入{target}？</AlertDialogTitle>
      <AlertDialogDescription>将「{work.title}」的 {work.chapterCount ?? work.chapters?.length ?? 0} 章正文追加到「{work.sourceProjectName}」末尾，接续该项目编号，同时处理这部作品保存的 {work.memoryCount ?? 0} 条记忆变化。新记忆自动加入故事记忆；已采纳或已忽略的记忆不重复写入，人工修改冲突留待处理。原有章节和作品库副本保留，同一作品只并入一次。</AlertDialogDescription>
    </AlertDialogHeader><AlertDialogFooter><AlertDialogCancel>取消</AlertDialogCancel><AlertDialogAction onClick={() => void merge()}>确认并入</AlertDialogAction></AlertDialogFooter></AlertDialogContent></AlertDialog>
  </>;
}
