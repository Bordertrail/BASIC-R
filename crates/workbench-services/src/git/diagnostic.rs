//! Only application-defined states are translated. Output produced by git,
//! a hook or a remote stays exactly as returned, even if it matches a label.
use std::{fmt, io};

#[derive(Clone, Debug)]
pub enum Issue {
    Exit(i32),
    Stale,
    StashListChanged,
    ReturningStashChanged,
    ReturningStashDirty,
    InvalidBranch,
    BranchExists,
    SwitchChanged,
    SwitchBusy,
    SwitchPending,
    SwitchReview,
    SwitchCommitUnavailable,
    SwitchCommitMessage,
    SwitchStashUnavailable,
    SwitchStashMissing,
    CommitFailed(std::sync::Arc<io::Error>),
    StashFailed(std::sync::Arc<io::Error>),
    CommitSaved(std::sync::Arc<io::Error>),
    StashSaved(std::sync::Arc<io::Error>),
    RemoteName,
    RemoteUrl,
    RemoteEncoding,
    RemoteChanged,
    SharedUrl,
    PushOverride,
    LocalTagChanged,
    TagDestination,
    TagEncoding,
    LocalChanged,
    DestinationChanged,
    NoDestination,
    Diverged,
    DifferentEndpoints,
    NoTracking,
    UpstreamFailed(String),
    AmendNoCommit,
    AmendBusy,
    AmendUnchanged,
    AmendChanged,
    AmendPublished,
    AmendShallow,
    AmendUnverified,
    AmendEncoding,
    RepositoryMoved,
    ConflictChanged,
    ConflictNotEditable,
    ConflictAbsent,
    ConflictMarkers,
    RoundRepository,
    RoundPaths,
    RoundEncoding,
    RoundCapture,
    RoundFile,
    NoRestore,
    RestoreChanged,
    IgnoreTracked(String),
    IgnoreNewline(String),
    IgnoreNested { path: String, source: String },
}
impl Issue {
    pub(super) fn error(self) -> io::Error {
        io::Error::other(self)
    }
    pub fn from_error(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }
    pub(super) fn copy_error(error: &io::Error) -> io::Error {
        if let Some(issue) = Self::from_error(error) {
            issue.clone().error()
        } else {
            io::Error::new(error.kind(), error.to_string())
        }
    }
    pub fn message(&self, english: bool) -> String {
        use Issue::*;
        let (zh, en) = match self {
            Exit(code) => {
                return if english {
                    format!("Git exited with status {code}.")
                } else {
                    format!("Git 已退出，状态码为 {code}。")
                };
            }
            AmendNoCommit => (
                "请先切换到已有提交的分支，再修订提交。",
                "Check out a branch with a commit before amending.",
            ),
            AmendBusy => (
                "请完成当前 Git 操作后再修订提交。",
                "Finish the current Git operation before amending.",
            ),
            AmendUnchanged => (
                "请修改提交说明，或选择包含已暂存的改动。",
                "Edit the commit message or include staged changes to amend this commit.",
            ),
            AmendChanged => (
                "提交、暂存改动或远程配置已更改，请重新检查。",
                "The commit, staged changes or remote configuration changed. Review again.",
            ),
            AmendPublished => (
                "此提交已发布。请另建一个提交来修正。",
                "This commit is already published. Create a new commit with your corrections.",
            ),
            AmendShallow => (
                "需要完整的历史记录才能确认远程是否已有此提交。",
                "Full history is needed to check whether this commit is on a remote.",
            ),
            AmendUnverified => (
                "Git 无法通过已配置的远程仓库核实此提交。",
                "Git could not verify the commit against the configured remotes.",
            ),
            AmendEncoding => (
                "无法将提交说明读取为 UTF-8。",
                "The commit message could not be read as UTF-8.",
            ),
            ConflictChanged => (
                "磁盘或索引中的冲突已改变。请重新加载后再保存。",
                "The conflict changed on disk or in the index. Reload it before saving.",
            ),
            ConflictNotEditable => (
                "无法将工作区文件作为 UTF-8 文本编辑。",
                "The working file cannot be edited as UTF-8 text.",
            ),
            ConflictAbsent => (
                "选中的版本中没有此文件。",
                "The selected version is absent.",
            ),
            ConflictMarkers => (
                "请先处理余下的冲突标记，再将此文件标记为已解决。",
                "Resolve the remaining conflict markers before marking this file resolved.",
            ),
            RoundRepository => (
                "请选择此工作区内的 Git 仓库。",
                "Choose a Git repository inside this workspace.",
            ),
            RoundPaths => (
                "本轮改动路径过多，请选择较小的仓库。",
                "This round has too many changed paths. Choose a smaller repository.",
            ),
            RoundEncoding => (
                "Git 返回了编辑器无法读取的路径。",
                "Git returned a path that this editor cannot read.",
            ),
            RoundCapture => (
                "记录基线时仓库发生了变化，请重新开始本轮。",
                "The repository changed while capturing the baseline. Start the round again.",
            ),
            RoundFile => (
                "读取时文件发生了变化。请刷新审查后重试。",
                "The file changed while it was being read. Refresh the review and try again.",
            ),
            NoRestore => (
                "此文件没有可还原的已跟踪未暂存改动。",
                "This file has no tracked, unstaged changes to restore.",
            ),
            RestoreChanged => (
                "差异已改变，请重新检查后再还原。",
                "The diff changed. Review it again before restoring.",
            ),
            IgnoreTracked(path) => {
                return if english {
                    format!("{path} is no longer untracked. Refresh Git and select it again.")
                } else {
                    format!("{path} 已不再是未跟踪文件。请刷新 Git 并重新选择。")
                };
            }
            IgnoreNewline(path) => {
                return if english {
                    format!(
                        "{path} contains a line break and cannot be added as a single .gitignore rule."
                    )
                } else {
                    format!("{path} 含有换行符，无法作为单条 .gitignore 规则添加。")
                };
            }
            IgnoreNested { path, source } => {
                return if english {
                    format!(
                        "{source} explicitly includes {path}. Update that rule to ignore the file."
                    )
                } else {
                    format!("{source} 明确包含 {path}。请修改对应规则以忽略此文件。")
                };
            }
            RepositoryMoved => (
                "Git 仓库位置已变更。请重新打开工作台。",
                "The Git repository has moved. Reopen the workbench.",
            ),
            Stale => (
                "Git 分支、索引或文件内容已变化，请刷新并重新检查",
                "The Git branch, index or file contents changed. Refresh and review again.",
            ),
            StashListChanged => (
                "储藏列表已更改。请刷新 Git 并重新选择条目。",
                "The stash list changed. Refresh Git and select the entry again.",
            ),
            ReturningStashChanged => (
                "此储藏条目已更改。请回到该分支，重新查看可用储藏。",
                "This stash entry changed. Return to the branch to review the available stashes again.",
            ),
            ReturningStashDirty => (
                "恢复储藏前，请先保存本地改动并完成当前 Git 操作。",
                "Save the local changes and finish any Git operation before restoring this stash.",
            ),
            InvalidBranch => (
                "请输入分支名称。",
                "Enter a branch name instead of a reference expression.",
            ),
            BranchExists => (
                "已存在同名分支。",
                "A branch with this name already exists.",
            ),
            SwitchChanged => (
                "审查后，分支或本地改动发生了变化。请刷新 Git 后重试。",
                "The branch or local changes changed after review. Refresh Git and try again.",
            ),
            SwitchBusy => (
                "切换分支前，请完成当前 Git 操作或解决冲突。",
                "Finish the current Git operation or resolve conflicts before switching branches.",
            ),
            SwitchPending => (
                "工作区仍有本地改动。",
                "The working tree still has local changes.",
            ),
            SwitchReview => (
                "请先检查本地改动，再切换分支。",
                "Review the local changes before switching branches.",
            ),
            SwitchCommitUnavailable => (
                "Git 无法提交已审查的改动。",
                "Git could not commit the reviewed changes.",
            ),
            SwitchCommitMessage => (
                "请先填写提交说明，再切换分支。",
                "Enter a commit message before switching.",
            ),
            SwitchStashUnavailable => (
                "此分支至少需要一个提交才能使用储藏。",
                "Stash requires an initial commit on this branch.",
            ),
            SwitchStashMissing => (
                "Git 未创建新的储藏条目。",
                "Git did not create a new stash entry.",
            ),
            CommitFailed(error) | StashFailed(error) | CommitSaved(error) | StashSaved(error) => {
                let detail = Self::from_error(error)
                    .map_or_else(|| error.to_string(), |nested| nested.message(english));
                let (zh, en) = match self {
                    CommitFailed(_) => (
                        "提交失败。已取消切换分支。",
                        "Commit failed. Branch switch canceled.",
                    ),
                    StashFailed(_) => (
                        "储藏失败。已取消切换分支。",
                        "Stash failed. Branch switch canceled.",
                    ),
                    CommitSaved(_) => (
                        "已创建提交。Git 未能完成分支切换。",
                        "The commit was created. Git did not complete the branch switch.",
                    ),
                    StashSaved(_) => (
                        "改动已保存到储藏。Git 未能完成分支切换。",
                        "The changes were saved in Stash. Git did not complete the branch switch.",
                    ),
                    _ => unreachable!(),
                };
                return format!("{}\n{detail}", if english { en } else { zh });
            }
            RemoteName => (
                "请输入有效的 Git 远程仓库名。",
                "Enter a valid Git remote name.",
            ),
            RemoteUrl => (
                "请在一行中输入地址或本地仓库路径。",
                "Enter a URL or local repository path on one line.",
            ),
            RemoteEncoding => (
                "无法将某个远程仓库名或地址读取为 UTF-8。",
                "A remote name or URL could not be read as UTF-8.",
            ),
            RemoteChanged => (
                "远程仓库配置已更改。请刷新后重试。",
                "This remote changed. Refresh before trying again.",
            ),
            SharedUrl => (
                "此地址来自继承配置或出现多次，请直接编辑 Git 配置。",
                "This URL is inherited or repeated. Edit its Git configuration directly.",
            ),
            PushOverride => (
                "推送地址来自继承配置或有多个值，请直接编辑 Git 配置。",
                "The push URL is inherited or has multiple values. Edit its Git configuration directly.",
            ),
            LocalTagChanged => (
                "本地标签已变更。请重新选择并检查新值。",
                "The local tag changed. Select it again and review the new value.",
            ),
            TagDestination => (
                "远程标签或推送目标已更改。请刷新预览。",
                "The remote tag or push destination changed. Refresh the preview.",
            ),
            TagEncoding => (
                "Git 返回的标签信息无法按 UTF-8 读取。",
                "Git returned tag information that could not be read as UTF-8.",
            ),
            LocalChanged => (
                "本地分支已变化。请刷新后重新查看。",
                "The local branch changed. Refresh and review it again.",
            ),
            DestinationChanged => (
                "远程分支或目标已变化。请重新检查推送。",
                "The remote branch or its destination changed. Review the push again.",
            ),
            NoDestination => (
                "无法读取所选推送目标。",
                "Could not read the selected push destination.",
            ),
            Diverged => (
                "此次更新无法快进。请先整合远程提交。",
                "This update is not a fast-forward. Integrate the remote commits first.",
            ),
            DifferentEndpoints => (
                "各推送目标对此引用的状态不同，请分别检查各远程仓库。",
                "The push destinations disagree on this ref. Review them as separate remotes.",
            ),
            NoTracking => (
                "远程仓库的抓取配置未跟踪此分支。",
                "The remote’s fetch configuration does not track this branch.",
            ),
            UpstreamFailed(reason) => {
                return if english {
                    format!("The push succeeded, but Git could not set the upstream. {reason}")
                } else {
                    format!("推送已成功，但 Git 无法设置上游分支。{reason}")
                };
            }
        };
        if english { en } else { zh }.into()
    }
}
impl fmt::Display for Issue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message(false))
    }
}
impl std::error::Error for Issue {}

#[test]
fn preserve_the_cause_when_localizing_or_copying_a_status_error() {
    let detail = "fatal: 本地/分支\nline two";
    let err = Issue::copy_error(&Issue::UpstreamFailed(detail.into()).error());
    assert_eq!(
        err.to_string(),
        format!("推送已成功，但 Git 无法设置上游分支。{detail}")
    );
    assert_eq!(
        Issue::from_error(&err).unwrap().message(true),
        format!("The push succeeded, but Git could not set the upstream. {detail}")
    );
    assert!(Issue::from_error(&io::Error::other(err.to_string())).is_none());
}
