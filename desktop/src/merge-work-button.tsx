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

type MergePreview = {
  chapterCount: number;
  memoryCount: number;
  firstIndex: number | null;
  lastIndex: number | null;
  firstNumber: number | null;
  lastNumber: number | null;
  chapterIds: string[];
};

export function MergeWorkButton({ work }: { work: Work }) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [mergedInSession, setMergedInSession] = useState(0);
  const [preview, setPreview] = useState<MergePreview | null>(null);
  const [forkedProjectId, setForkedProjectId] = useState<string | null>(
    work.isBranch ? (work.mergedProjectId ?? null) : null,
  );
  const [forkName, setForkName] = useState(work.title);
  const [conflicts, setConflicts] = useState(0);
  const mergedCount = Math.max(mergedInSession, work.mergedChapterCount ?? 0);
  const pendingCount = Math.max(0, work.chapterCount - mergedCount);

  async function previewMerge() {
    setBusy(true);
    try {
      const result = await api<MergePreview>(`/api/works/${work.id}/merge-preview`);
      if (result.chapterCount === 0) {
        setMergedInSession(work.chapterCount);
        notify.info("暂无新增章节待并入。");
        return;
      }
      setPreview(result);
      setOpen(true);
    } catch (error) { notify.error(error instanceof Error ? error.message : String(error)); }
    finally { setBusy(false); }
  }

  async function merge() {
    if (!preview) return;
    setOpen(false); setBusy(true);
    try {
      const result = await api<{
        merge: { chapterCount: number; memoryAdded: number; memoryConflicts: number; memorySkipped: number };
        alreadyMerged: boolean;
        mergedChapterCount: number;
      }>(`/api/works/${work.id}/merge`, "POST", { confirmed: true, expectedRange: preview });
      setMergedInSession(result.mergedChapterCount);
      setConflicts(result.alreadyMerged ? 0 : result.merge.memoryConflicts);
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
      notify.success(
        result.alreadyForked
          ? `已存在由本分支派生的新项目「${result.project.name}」。`
          : `已创建新项目「${result.project.name}」（共 ${result.merge.chapterCount} 章、${result.merge.memoryAdded} 条记忆）。`,
        { description: "原项目的所有章节与记忆保持原样，未作任何修改。" },
      );
    } catch (error) { notify.error(error instanceof Error ? error.message : String(error)); }
    finally { setBusy(false); }
  }

  if (work.currentWorkId) {
    return work.currentWorkAvailable ? (
      <Button asChild variant="outline" size="sm">
        <Link to={`/works/${work.currentWorkId}`}>打开当前作品</Link>
      </Button>
    ) : <span className="text-sm text-muted-foreground">历史快照</span>;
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
              将原著截至创作起点的正文与本分支的 {work.chapterCount ?? work.chapters?.length ?? 0} 章新内容合并为独立项目。原著前段的记忆与本分支已采纳的记忆会一并复制，未裁决的分支提案可在新项目的故事记忆中继续审阅。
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
  const merged = mergedCount > 0 && pendingCount === 0;
  return <>
    <Button
      variant="outline"
      size="sm"
      disabled={busy || pendingCount === 0 || !work.sourceProjectId}
      onClick={() => void previewMerge()}
    >
      {busy ? <Loader2 className="size-4 animate-spin motion-reduce:animate-none" /> : merged ? <Check className="size-4" /> : <BookPlus className="size-4" />}
      {!work.sourceProjectId ? `${target}已删除` : merged ? `已并入${target}` : busy ? "正在处理…" : mergedCount > 0 ? "并入新增章节" : `一键并入${target}`}
    </Button>
    {work.sourceProjectId && mergedCount > 0 && (
      <span className="text-xs text-muted-foreground">
        已并入 {mergedCount} 章{pendingCount > 0 && ` · 待并入 ${pendingCount} 章`}
      </span>
    )}
    {conflicts > 0 && work.sourceProjectId && <Link className="text-xs underline" to={`/projects/${work.sourceProjectId}/memory`}>查看记忆冲突</Link>}
    <AlertDialog open={open} onOpenChange={setOpen}><AlertDialogContent><AlertDialogHeader>
      <AlertDialogTitle>确认并入{target}？</AlertDialogTitle>
      <AlertDialogDescription>
        {preview && <>将「{work.title}」的第 {preview.firstNumber}{preview.lastNumber !== preview.firstNumber && `–${preview.lastNumber}`} 章（共 {preview.chapterCount} 章）追加到「{work.sourceProjectName}」末尾。
          {preview.memoryCount > 0 && `同时处理本批章节关联的 ${preview.memoryCount} 条记忆变化，冲突留待处理。`}</>}
      </AlertDialogDescription>
    </AlertDialogHeader><AlertDialogFooter><AlertDialogCancel>取消</AlertDialogCancel><AlertDialogAction onClick={() => void merge()}>确认并入</AlertDialogAction></AlertDialogFooter></AlertDialogContent></AlertDialog>
  </>;
}
