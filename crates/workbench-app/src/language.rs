//! Only static interface strings go through this table. File contents, shell
//! output, paths and draft text are never translation keys.
use std::sync::OnceLock;
static ENGLISH: OnceLock<bool> = OnceLock::new();
pub fn init(english: bool) {
    let _ = ENGLISH.set(english);
}
pub fn english_enabled() -> bool {
    ENGLISH.get() == Some(&true)
}
pub fn fonts_title() -> &'static str {
    if english_enabled() { "Fonts" } else { "字体" }
}
pub fn tr(label: &'static str) -> &'static str {
    if english_enabled() {
        english(label)
    } else {
        label
    }
}
// The service toolbar uses title case. The launcher's suggestion menu uses
// "Open a shell"; both are displayed as 打开 Shell in Simplified Chinese.
pub fn service_button(label: &'static str) -> &'static str {
    if english_enabled() {
        english_service_button(label)
    } else {
        label
    }
}
fn english_service_button(label: &'static str) -> &'static str {
    if label == "打开 Shell" {
        "Open Shell"
    } else {
        english(label)
    }
}

// Translate the validation messages emitted by the workspace configuration
// reader and review dialog. Preserve arbitrary file-system diagnostics.
pub fn workspace_error(error: std::io::Error) -> String {
    let message = error.to_string();
    if error.kind() != std::io::ErrorKind::InvalidData {
        return message;
    }
    let label = match message.as_str() {
        "项目配置必须为不超过 64 KiB 的普通文件" | "配置必须是普通文件" | "项目配置超过 64 KiB" => {
            "请使用小于 64 KB 的普通工作区配置文件。"
        }
        "请提供前端、后端或任务命令" | "服务命令必须是单行文本" => {
            "请提供前端、后端或任务命令。"
        }
        "服务命令必须是单行文本且不超过 64 KiB" => {
            "服务命令必须是单行文本且不超过 64 KiB"
        }
        "最多允许 64 个名称唯一且命令为单行的任务" | "任务格式错误" => {
            "最多可配置 64 项任务，每项名称唯一，命令占一行。"
        }
        "服务地址必须为本机 HTTP 或 HTTPS 地址" | "服务地址格式错误" => {
            "请为每个服务使用 localhost、127.0.0.1 或 ::1 上的 HTTP 或 HTTPS 地址。"
        }
        "配置必须是 JSON 对象" => "请使用 JSON 对象作为工作区配置。",
        "项目文件夹已不可用。" => "项目文件夹已不可用。",
        "没有配置变更" => "请至少选择一个命令或任务。",
        "配置已在磁盘上更改，请关闭预览并重新生成" => {
            "磁盘上的配置已更改。请关闭此预览并重新生成。"
        }
        _ => return message,
    };
    tr(label).to_owned()
}
pub fn git_error(error: std::io::Error) -> String {
    workbench_services::git::Issue::from_error(&error).map_or_else(
        || error.to_string(),
        |issue| issue.message(english_enabled()),
    )
}

pub fn document_error(error: &std::io::Error) -> String {
    let message = error.to_string();
    if !english_enabled() {
        return message;
    }
    if let Some(retained) = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<workbench_services::files::SaveRecovery>())
    {
        use std::error::Error;
        let cause = retained
            .source()
            .and_then(|e| e.downcast_ref::<std::io::Error>())
            .map(document_error)
            .unwrap_or_default();
        return format!(
            "Check both versions before saving again.\nCurrent file: {}\nRetained file: {}\n{cause}",
            retained.target.display(),
            retained.backup.display()
        );
    }
    match message.as_str() {
        "文件正在被其他进程写入" => "Another process is writing this file.".into(),
        "磁盘文件已变更，未保存。请比较或重新加载。" => {
            "The file has changed on disk. Compare the versions or reload before saving.".into()
        }
        "无法安全替换只读、硬链接或特殊权限文件" => {
            "Cannot safely replace a read-only file, hard link or file with special permissions."
                .into()
        }
        "无法保留原始文件权限" => "Cannot preserve the original file permissions.".into(),
        "不能保存包含空字符的文本" => {
            "Cannot save text containing a null character.".into()
        }
        "文件超过 2 MiB" | "编码后文件超过 2 MiB" => "The file exceeds 2 MiB.".into(),
        "请选择完整的文件路径" => "Choose an absolute file path.".into(),
        "复核期间保留的文件发生变化" => {
            "The retained file changed during verification.".into()
        }
        "交换期间检测到文件内容或身份变化" => {
            "The file or its contents changed during the save.".into()
        }
        "仅支持普通文件" => "Only regular files are supported.".into(),
        _ => translate_search_error(&message).unwrap_or(message),
    }
}
pub fn search_error(error: std::io::Error) -> String {
    let message = error.to_string();
    if !english_enabled() {
        return message;
    }
    translate_search_error(&message).unwrap_or(message)
}
fn translate_search_error(message: &str) -> Option<String> {
    let label = match message {
        "缺少项目搜索程序。" => "The project search executable is missing.",
        "某一行上的正则匹配项过多，请缩小匹配范围。" => {
            "A line produced too many regex matches. Narrow your search pattern."
        }
        "项目搜索结果不完整。" => "The search returned an incomplete result.",
        "无法读取项目搜索结果" => "Could not read search results.",
        "无法读取项目搜索诊断" => "Could not read search diagnostics.",
        "无效的搜索路径记录" => "Invalid search path record.",
        "编辑器仅支持不超过 2 MiB 的文件" => "The editor supports files up to 2 MiB.",
        "编辑器仅支持 UTF-8 文本文件" => "The editor only supports UTF-8 text files.",
        "路径包含符号链接或已移出项目" => {
            "The path contains a symbolic link or is outside the project."
        }
        other => {
            let status = other
                .strip_prefix("项目搜索已退出，状态码为 ")?
                .strip_suffix('。')?
                .parse::<i32>()
                .ok()?;
            return Some(format!("Project search exited with status {status}."));
        }
    };
    Some(label.into())
}
#[test]
fn search_translation_preserves_path_and_parser_diagnostics() {
    assert_eq!(
        translate_search_error("项目搜索已退出，状态码为 2。").as_deref(),
        Some("Project search exited with status 2.")
    );
    assert_eq!(
        translate_search_error("regex parse error: 缺少项目搜索程序。"),
        None
    );
    assert_eq!(english("显示前 200 个结果"), "Showing first 200 results");
    assert_eq!(
        english("↑↓ 预览   双击或按 ↩ 打开"),
        "↑↓ Preview   Double-click or ↩ to open"
    );
}
fn english(label: &'static str) -> &'static str {
    match label {
        "出了点问题。😭" => "Oh, no. 😭",
        "无法打开工作区。" => "Could not open the workspace.",
        "切换项目工作区" => "Switch Project Workspace",
        "无法启动服务。" => "Unable to start the service.",
        "无法打开 Shell。" => "Unable to open a shell.",
        "个服务运行中" => "services running",
        "启动后端" => "Start Backend",
        "启动前端" => "Start Frontend",
        "可以连接" => "Ready to connect",
        "无启动命令" => "No start command",
        "正在检查端口…" => "Checking port…",
        "确认当前 Codex 标签已进入输入框。填入后请自行检查并发送。" => {
            "Check the current Codex tab is ready for input. Review the draft before sending."
        }
        "未确认 Codex 前台进程。仅复制到剪贴板，请勿粘贴到 Shell。" => {
            "Codex is not verified in the foreground. Copy only. Do not paste into a shell."
        }
        "将填入项目主 Codex 标签。请在终端中检查后自行发送。" => {
            "Insert into the primary Codex tab for this project. Review it in the terminal before sending."
        }
        "草稿已排入终端，请在 Codex 中检查后发送" => {
            "Draft inserted. Review it in Codex before sending."
        }
        "已复制草稿" => "Draft copied",
        "Codex 草稿" => "Codex Draft",
        "复制草稿" => "Copy Draft",
        "确认填入" => "Confirm Insertion",
        "已加入上下文" => "Added to context",
        "上下文篮子不可用或已满" => "Context basket unavailable or full",
        "将报错加入 Codex 上下文" => "Add Error to Codex Context",
        "将报错填入 Codex" => "Send Failure to Codex",
        "请在 basic-workspace.json 中添加 tasks 数组，并填写 name 和 command。" => {
            "Add a tasks array with name and command in basic-workspace.json."
        }
        "最近运行记录" => "Recent Runs",
        "退出码" => "Exit",
        "运行失败" => "Failed to run",
        "任务历史写入失败" => "Failed to save task history",
        "终端创建失败" => "Failed to create terminal",
        "已在 Finder 中显示" => "Revealed in Finder",
        "已复制构建产物" => "Build artifact copied",
        "无法操作构建产物" => "Could not access build artifact",
        "所选文件已变化，请重新确认。" => {
            "The selection changed. Review the files again."
        }
        "无法移到废纸篓" => "Could not move to Trash",
        "将 {} 项移到废纸篓？" => "Move {} items to the Trash?",
        "将 {} 移到废纸篓？" => "Move {} to the Trash?",
        "无法打开文件操作对话框。" => "Unable to open the file operation dialog.",
        "请先关闭受影响的项目窗口或完成其中的编辑。" => {
            "Close the affected project window or finish editing there first."
        }
        "无法填入草稿。请确认 Codex 窗格已打开并可输入。" => {
            "Could not insert the draft. Check that the Codex pane is open and writable."
        }
        "Codex 当前不在前台运行。请在下方窗格启动或恢复 Codex，再重试。" => {
            "Codex is not running in the foreground. Start or resume it in the lower pane, then try again."
        }
        "无法填入。请检查 Codex 前台进程和输入框，重新打开草稿。" => {
            "Could not insert. Check the foreground Codex process and input field, then reopen the draft."
        }
        "Codex 上下文篮子" => "Codex Context Basket",
        "清空篮子" => "Clear Basket",
        "给 Codex 的需求（可选）" => "Request for Codex (optional)",
        "代码" => "Code",
        "任务报错" => "Task error",
        "在 Codex 中检查草稿，然后按回车发送。" => {
            "Review the draft in Codex, then press Return to send."
        }
        "从文件面板添加文件或代码，从 Git 添加差异，或从任务面板添加报错。" => {
            "Add files or code from Files, diffs from Git, or errors from Tasks."
        }
        "Codex 上下文篮子已满。请移除一项后重试。" => {
            "The Codex context basket is full. Remove an item and try again."
        }
        "无法打开 Codex 上下文篮子。" => "Could not open the Codex context basket.",
        "下载并安装最新版本" => "Download and install the latest version",
        "正在安装更新并准备重新启动" => "Installing update and preparing to restart",
        "正在检查可用更新，请稍候" => {
            "Please wait while we check for available updates"
        }
        "正在下载更新包" => "Downloading the update package",
        "正在解压并准备更新" => "Extracting and preparing the update",
        "更新 BASIC-R 并重新启动" => "Update BASIC-R and Restart",
        "取消或跳过更新" => "Cancel or Skip Update",
        "关闭当前更新流程" => "Dismiss the current update process",
        "启用自动更新？" => "Enable automatic updates?",
        "BASIC-R 可以在后台自动检查更新。" => {
            "BASIC-R can automatically check for updates in the background."
        }
        "暂不" => "Not Now",
        "正在检查更新…" => "Checking for updates…",
        "有可用更新" => "Update Available",
        "版本：" => "Version:",
        "大小：" => "Size:",
        "发布日期：" => "Released:",
        "跳过" => "Skip",
        "安装并重新打开" => "Install and Relaunch",
        "正在下载更新" => "Downloading Update",
        "正在准备更新" => "Preparing Update",
        "未发现更新" => "No Updates Found",
        "当前已是最新版本。" => "You're already running the latest version.",
        "更新失败" => "Update Failed",
        "重试" => "Retry",
        "正在安装…" => "Installing…",
        "重启以完成更新" => "Restart to Complete Update",
        "需要重启" => "Restart Required",
        "更新已就绪，请重启应用完成安装。" => {
            "The update is ready. Please restart the application to complete the installation."
        }
        "立即重启" => "Restart Now",
        "稍后重启" => "Restart Later",
        "发行说明" => "Release Notes",
        "正在下载" => "Downloading",
        "正在准备" => "Preparing",
        "分屏显示全部服务" => "Show all services",
        "请在上方启动服务或打开 Shell。" => "Start a service or open a shell above.",
        "打开服务页面" => "Open Service Page",
        "前端本地地址" => "Frontend local URL",
        "后端本地地址" => "Backend local URL",
        "更改所有 BASIC-R 窗口的背景" => "Change the background in all BASIC-R windows",
        "刷新 Git" => "Refresh Git",
        "更多" => "More",
        "改动" => "Changes",
        "储藏" => "Stash",
        "无法读取 Git 状态" => "Git status unavailable",
        "此文件夹内没有 Git 仓库" => "No Git repository in this folder",
        "选择 Git 视图" => "Choose Git view",
        "分支列表" => "Branch list",
        "分支和标签" => "Branches and tags",
        "改动文件" => "Changed files",
        "提交历史" => "Commit history",
        "储藏条目" => "Stash entries",
        "提交记录" => "Commits",
        "取消选择 {}" => "Deselect {}",
        "选择 {}" => "Select {}",
        "保存抓取地址" => "Save fetch URL",
        "保存推送地址" => "Save push URL",
        "{} 个推送目标" => "{} push destinations",
        "{} 已有一个内容不同的同名标签。" => {
            "{} already has a different tag with this name."
        }
        "{} 已有此标签。" => "This tag is already on {}.",
        "在 {} 上创建标签" => "Create tag on {}",
        "正在检查远程标签…" => "Checking remote tag…",
        "正在推送标签…" => "Pushing tag…",
        "远端对象" => "Remote object",
        "本地对象" => "Local object",
        "检查标签推送" => "Review Tag Push",
        "检查标签推送…" => "Review Tag Push…",
        "目标" => "Target",
        "标签对象" => "Tag object",
        "要推送此标签，请先在同步面板添加远程仓库。" => {
            "Add a remote in Sync to push this tag."
        }
        "基于" | "基于分支" => "Based on",
        "来源分支" => "Merge from",
        "目标本地分支" => "Merge into",
        "检查合并方向" => "Review Merge",
        "将先切换到目标分支，合并后停留在该分支，不会推送。" => {
            "Switch to the target branch first and stay there. No push."
        }
        "恢复储藏" => "Apply Stash",
        "全部改动" => "All Changes",
        "差异" => "Diff",
        "☐ 恢复原暂存状态" => "☐ Restore the original staged state",
        "☑ 恢复原暂存状态" => "☑ Restore the original staged state",
        "{} 的储藏改动" => "Stashed Changes for {}",
        "没有已暂存的改动。" => "No changes were staged.",
        "正在加载差异…" => "Loading diff…",
        "图标操作失败" => "Icon action failed",
        "BASIC-R 应用图标" => "BASIC-R Application Icon",
        "点击切换图标样式" => "Click to cycle through icon variants",
        "复制图标配置" => "Copy Icon Config",
        "基于 Ghostty 的项目工作区" => "Project workspace built on Ghostty",
        "文档" => "Docs",
        "构建版本" => "Build",
        "版本" => "Version",
        "替换整个合并结果并暂存所选版本？" => {
            "Replace the entire merge result and stage the selected version?"
        }
        "放弃合并编辑？磁盘文件将保持不变。" => {
            "Discard your merge edits? The file on disk will stay as it is."
        }
        "依次保留当前版本和传入版本的行" => {
            "Keep current lines and then incoming lines"
        }
        "将传入版本的行用于所选冲突" => "Use incoming lines for the selected conflict",
        "将当前版本的行用于所选冲突" => "Use current lines for the selected conflict",
        "下一个冲突" => "Next conflict",
        "上一个冲突" => "Previous conflict",
        "整个文件" => "Whole File",
        "当前版本 · 阶段 2" => "Current · stage 2",
        "传入版本 · 阶段 3" => "Incoming · stage 3",
        "文件已无法作为文本编辑，合并草稿已保留。" => {
            "The file can no longer be edited as text. Your merge edits have been kept."
        }
        "结果已改变，请选择冲突后重试。" => {
            "The result changed. Select the conflict and try again."
        }
        "请先保存编辑器中的更改。" => "Save your edits before continuing.",
        "无法读取冲突" => "Conflict unavailable",
        "冲突已解决" => "Conflict resolved",
        "处理剩余冲突标记" => "Resolve the remaining markers",
        "请选择下方的文件版本" => "Choose a file version below",
        "此版本中没有该文件" => "File absent in this version",
        "保留两者" => "Both",
        "基准版本" => "Base",
        "传入版本" => "Incoming",
        "重新加载源版本" => "Reload Sources",
        "二进制文件" => "Binary file",
        "此侧没有文件" => "File absent on this side",
        "无差异" | "没有差异" => "No diff",
        "当前 · 阶段 2" | "我们的版本 · 阶段 2" => "Ours · stage 2",
        "传入 · 阶段 3" | "对方的版本 · 阶段 3" => "Theirs · stage 3",
        "上一区块" | "上一个改动块" => "Previous hunk",
        "下一区块" | "下一个改动块" => "Next hunk",
        "区块" | "改动块" => "Hunk",
        "个区块" | "个改动块" => "hunks",
        "完整差异" | "全部差异" => "Full Diff",
        "还原区块…" | "还原改动块…" => "Restore Hunk…",
        "撤销暂存区块" | "取消暂存改动块" => "Unstage Hunk",
        "暂存区块" | "暂存改动块" => "Stage Hunk",
        "选择区块" | "选择改动块" => "Select Hunk",
        "差异过大 · 预览已截断" | "差异较大，预览已截断" => {
            "Large diff · preview truncated"
        }

        "将 BASIC-R 设为默认终端" => "Make BASIC-R the Default Terminal",
        "终端检查器" => "Terminal Inspector",
        "语言…" => "Language…",
        "为所有 BASIC-R 窗口设置字体和文件树配色" => {
            "Configure fonts and file tree colors for all BASIC-R windows"
        }
        "标记和扩展名" => "Marker & Extension",
        "扩展名" => "Extension",
        "恢复颜色" => "Reset Color",
        "添加扩展名" => "Add Extension",
        "输入一个扩展名，例如 .md" => "Enter one file extension, such as .md",
        "恢复默认设置" => "Restore Defaults",

        "显示项目文件（⌃⇧E）" => "Show project files (⌃⇧E)",
        "显示 Git 工作台（⌃⇧G）" => "Show Git Workbench (⌃⇧G)",
        "搜索项目（连按两次 Shift）" => "Search Project (double Shift)",
        "本轮改动审查" => "Round Review",
        "收起上方面板" => "Collapse upper panel",
        "重新加载文件" => "Reload file",
        "在文档中查找（⌘F）" => "Find in Document (⌘F)",
        "在 Google Chrome 中打开已保存的 HTML 文件" => {
            "Open the saved HTML file in Google Chrome"
        }
        "将未保存的编辑与磁盘文件对比" => {
            "Compare unsaved edits with the file on disk"
        }
        "后退" => "Go Back",
        "前进" => "Go Forward",
        "筛选展开的文件树中的文件和文件夹" => {
            "Filter files and folders in the expanded tree"
        }

        "取消固定文件" => "Unpin File",
        "文件操作" => "File actions",
        "定位当前文件" => "Select Opened File",
        "正在处理文件" => "Working with files",
        "展开的文件夹中没有匹配项" => "No matches in expanded folders",
        "已加入 Git" => "Added to Git",
        "已从 Git 删除" => "Deleted in Git",
        "已修改" => "Modified",
        "已重命名" => "Renamed",
        "文件类型已改变" => "File type changed",
        "合并冲突" => "Merge conflict",
        "未跟踪" => "Untracked",
        "刷新文件树" => "Refresh the file tree",
        "关闭所有标签页" => "Close All Tabs",
        "将文件引用加入 Codex 上下文" => "Add File References to Codex Context",
        "将文件引用填入 Codex" => "Send File Reference to Codex",
        "配置错误" => "Configuration Errors",
        "拖拽复制" => "Drag to copy",
        "构建产物" => "Build Artifacts",
        "构建产物（{}）" => "Build Artifacts ({})",
        "已达到扫描上限" => "Scan limit reached",
        "任务结束后自动刷新产物。" => "Artifacts refresh when the task finishes.",
        "未找到构建产物。" => "No build artifacts found.",
        "正在扫描…" => "Scanning…",
        "路径包含隐藏控制字符或无效文本。" => {
            "The path contains hidden control characters or invalid text."
        }
        "仅支持本机文件或文件夹。" => "Only local files and folders are supported.",
        "文件已改变，请重新打开。" => "The file changed. Open it again to review.",
        "允许 BASIC-R 执行此文件吗？" => "Allow BASIC-R to execute this file?",
        "无法打开文件" => "Cannot open file",
        "选择搜索文件夹" => "Choose Search Folder",
        "无法打开项目搜索窗口" => "Could not open project search",
        "无法打开文件夹选择器" => "Could not open the folder chooser",
        "搜索结果" => "Search results",
        "打开结果" => "Open Result",
        "搜索文字" => "Search text",
        "输入要搜索的文字" => "Enter text to search",
        "搜索" => "Search",
        "在文档中查找" => "Find in Document",
        "上一个匹配项" => "Previous Match",
        "下一个匹配项" => "Next Match",
        "没有匹配项" => "No matches",
        "正在加载预览…" => "Loading preview…",
        "匹配行已不在文件中。" => "The matched line is no longer in the file.",
        "第 {} 行" => "Ln {}",
        "项目搜索已排除此文件夹。" => "This folder is excluded from project search.",
        "正则" => "Regex",
        "显示前 200 个结果" => "Showing first 200 results",
        "1 个结果" => "1 result",
        "{} 个结果" => "{} results",
        "↑↓ 预览   双击或按 ↩ 打开" => "↑↓ Preview   Double-click or ↩ to open",
        "↑↓ 选择   ↩ 打开" => "↑↓ Select   ↩ Open",
        "请选择此项目内的文件夹。" => "Choose a folder inside this project.",
        "显示或隐藏所有终端" => "Show/Hide All Terminals",
        "恢复默认大小" => "Return To Default Size",
        "置顶" => "Float on Top",
        "设为默认" => "Use as Default",
        "将所有窗口移到前面" => "Bring All to Front",
        "关闭其他标签页？" => "Close Other Tabs?",
        "关闭右侧标签页？" => "Close Tabs on the Right?",
        "此标签页内运行中的进程将终止。" => {
            "Any running processes in this tab will be terminated."
        }
        "其他标签页内运行中的进程将终止。" => {
            "Any running processes in the other tabs will be terminated."
        }
        "右侧标签页内运行中的进程将终止。" => {
            "Any running processes in the tabs to the right will be terminated."
        }
        "关闭“{}”？" => "Close “{}”?",
        "有 {} 个窗口中仍有进程在运行。要在关闭前检查这些窗口吗？" => {
            "You have {} windows with running processes. Do you want to review these windows before closing?"
        }
        "退出 BASIC-R？" => "Quit BASIC-R?",
        "终端内还有进程在运行。退出将终止该进程。" => {
            "The terminal still has a running process. If you quit, the process will be killed."
        }
        "有 {} 个窗口中仍有进程在运行。要在退出前检查这些窗口吗？" => {
            "You have {} windows with running processes. Do you want to review these windows before quitting?"
        }
        "如果跳过窗口检查，所有运行中的进程都将终止。" => {
            "If you don't review your windows, any running processes will be terminated"
        }
        "终止" => "Terminate",
        "终止进程" => "Terminate Processes",
        "退出前请先处理此项目的未保存文件" => {
            "Review the unsaved file in this project before quitting."
        }
        "窗口或运行中的任务已变化，请重新确认退出。" => {
            "Windows or running tasks changed. Please confirm quit again."
        }
        "无法打开退出确认窗口。" => "Could not show the quit confirmation.",
        "检查窗口…" => "Review Windows…",
        "关闭标签页？" => "Close Tab?",
        "Codex 会话…" => "Codex Sessions…",
        "添加备注…" => "Add Note…",
        "编辑备注…" => "Edit Note…",
        "Codex 标签备注" => "Codex Tab Note",
        "输入备注，留空可清除" => "Enter a note or leave blank to clear",
        "Ghostty 官方文档" => "Upstream Ghostty Documentation",
        "BASIC-R 已使用此快捷键，请试试其他组合。" => {
            "This shortcut is already used by BASIC-R. Try another combination."
        }
        "默认快捷键已被 BASIC-R 占用。" => {
            "The default shortcut is already used by BASIC-R."
        }
        "BASIC-R 设置" => "BASIC-R Settings",
        "BASIC-R 运行时，可以在任何应用中呼出剪贴板窗口。" => {
            "Opens the clipboard window from any app while BASIC-R is running."
        }
        "macOS 无法注册此快捷键，请试试其他组合。" => {
            "macOS could not register this shortcut. Try another combination."
        }
        "⌘ 单击路径，在上方打开文件" => "⌘-click a file path to open it",
        "中" => "Middle",
        "中止" => "Abort",
        "中止 {}？" => "Abort {}?",
        "进行中 · {}" => "In progress · {}",
        "{} 处冲突" => "{} conflicts",
        "Git 会撤销此操作，解决冲突时所做的编辑可能会丢失。" => {
            "Git will undo this operation. Conflict-resolution edits may be lost."
        }
        "无法打开中止确认窗口。" => "Could not open the abort confirmation.",
        "Git 操作状态已改变。请刷新 Git 后重试。" => {
            "The Git operation changed. Refresh Git and try again."
        }
        "二进制版本" => "Binary version",
        "仅本地" => "Local only",
        "任务模块" => "Task Modules",
        "使用主题颜色" => "Use Theme Color",
        "使用传入版本" => "Use Incoming Version",
        "使用当前版本" => "Use Current Version",
        "查找选中的文字" => "Use Selection for Find",
        "使用抓取地址" => "Use fetch URL",
        "保存" => "Save",
        "保存并标记为已解决" => "Save and Mark Resolved",
        "保存配置" => "Save Configuration",
        "保留删除" => "Keep Deletion",
        "停止" => "Stop",
        "停用" => "Disable",
        "全局快捷键" => "Global shortcut",
        "全局快捷键不可用" => "Global shortcut unavailable",
        "全选" => "Select All",
        "工作区记录损坏，已恢复最近一次有效记录。原记录保存在" => {
            "The workspace data was damaged. The last working copy was restored. The original is saved at"
        }
        "工作区记录损坏，已恢复默认布局。原记录保存在" => {
            "The workspace data was damaged. The default layout was restored. The original is saved at"
        }
        "当前版本无法读取较新的工作区记录，原记录已保留。" => {
            "This version cannot read the newer workspace data. The original has been preserved."
        }
        "无法读取工作区记录" => "Unable to read workspace data",
        "检查更新…" => "Check for Updates...",
        "无法检查更新" => "Unable to Check for Updates",
        "无法加载更新组件。请重新安装 BASIC-R。" => {
            "The updater could not be loaded. Reinstall BASIC-R."
        }
        "此版本尚未配置 BASIC-R 更新源和签名公钥。" => {
            "This build has no BASIC-R update feed and signing public key configured."
        }
        "关于 BASIC-R" => "About BASIC-R",
        "关闭" => "Close",
        "关闭其他标签页" => "Close Other Tabs",
        "关闭右侧标签页" => "Close Tabs to the Right",
        "关闭左侧标签页" => "Close Tabs to the Left",
        "关闭文件标签" => "Close File Tab",
        "关闭标签页" => "Close Tab",
        "关闭窗口" => "Close Window",
        "新建项目 Shell" => "New Project Shell",
        "关闭终端标签页" => "Close Terminal Tab",
        "关闭终端？" => "Close Terminal?",
        "终端内还有进程在运行。关闭终端将终止该进程。" => {
            "The terminal still has a running process. If you close the terminal the process will be killed."
        }
        "关闭终端标签页？" => "Close Terminal Tab?",
        "其他已配置地址" => "Additional configured URLs",
        "重新复制" => "Copy Again",
        "写入配置" => "Write Configuration",
        "撤销全部暂存" | "取消全部暂存" => "Unstage All",
        "暂存全部" => "Stage All",
        "忽略所选" => "Ignore Selected",
        "撤销暂存所选" => "Unstage Selected",
        "暂存所选" => "Stage Selected",
        "修改上次提交…" | "修订…" => "Amend…",
        "审查并修改上次未发布的提交" | "查看并修订上次未发布的提交" => {
            "Review and amend the last unpublished commit"
        }
        "工作区干净" | "工作区无改动" => "Working tree clean",
        "冲突" => "Conflicts",
        "分支" => "Branch",
        "分支与标签" => "Branches & Tags",
        "切换" => "Switch",
        "切换全屏" => "Toggle Full Screen",
        "创建并切换" => "Create and Switch",
        "创建标签" => "Create Tag",
        "删除" => "Delete",
        "删除本地标签…" => "Delete Local Tag…",
        "管理远程仓库" => "Manage Remotes",
        "＋ 添加远端" => "＋ Add Remote",
        "新建远程仓库" => "New Remote",
        "添加远程仓库" => "Add Remote",
        "已保存远程仓库配置" => "Remote configuration saved",
        "移除远程仓库…" => "Remove Remote…",
        "推送时使用抓取地址" => "Use Fetch URL for Push",
        "例如 origin" => "e.g. origin",
        "远程仓库名称" => "Remote name",
        "Git 地址或本地路径" => "Git URL or local path",
        "在项目文件夹打开 Shell" => "Open a shell in the project folder",
        "运行已配置的命令" => "Start the configured command",
        "重启正在运行的命令" => "Restart the running command",
        "停止正在运行的命令" => "Stop the running command",
        "请在项目工具中生成启动命令。" => {
            "Use Generate Start Commands in Project Tools."
        }
        "使用已配置的服务替换此终端？" => {
            "Replace this terminal with the configured service?"
        }
        "无法中断服务。" => "Unable to interrupt the service.",
        "请关闭只读模式后再停止服务。" => "Turn off Read-Only to stop the service.",
        "终端发出中断信号后，服务仍在运行。" => {
            "The service did not stop after the terminal interrupt."
        }
        "刷新" => "Refresh",
        "刷新审查" => "Refresh Review",
        "刷新预览" => "Refresh Preview",
        "前端" => "Frontend",
        "剪切" => "Cut",
        "剪贴板历史" => "Clipboard History",
        "剪贴板历史…" => "Clipboard History…",
        "剪贴板历史服务已停止" => "Clipboard history service stopped",
        "加载更多" => "Load More",
        "区分大小写" => "Match Case",
        "历史" => "History",
        "原先已暂存" => "Originally Staged",
        "发布分支" => "Publish Branch",
        "取消" => "Cancel",
        "取消固定" => "Unpin",
        "只读" => "Read-only",
        "上一页" => "Previous Page",
        "下一页" => "Next Page",
        "键位表" => "Key Table",
        "按键序列" => "Key Sequence",
        "键位表是一组可用其他按键激活的按键绑定。在停用之前，按键会按该表处理。" => {
            "A key table is a named set of keybindings, activated by some other key. Keys are interpreted using this table until it is deactivated."
        }
        "按键序列是一组触发操作的按键。当前有一个序列等待后续按键。" => {
            "A key sequence is a series of key presses that trigger an action. A pending key sequence is currently active."
        }
        "拒绝" => "Deny",
        "允许" => "Allow",
        "终端进程已变化，剪贴板请求已取消" => {
            "The terminal process changed. Clipboard request cancelled."
        }
        "粘贴下列文本可能会在终端中执行命令。" => {
            "Pasting this text may execute commands in the terminal."
        }
        "应用程序正在请求读取剪贴板。下方是将要提供的内容。" => {
            "An application wants to read the clipboard. The requested contents are shown below."
        }
        "应用程序正在请求写入剪贴板。下方是将要写入的内容。" => {
            "An application wants to write the contents below to the clipboard."
        }
        "在本次会话记住此选择" => "Remember this choice for the session",
        "只读模式" => "Read-Only Mode",
        "终端处于只读模式。仍可查看、选择和滚动内容，正在运行的应用不会收到输入。" => {
            "This terminal is in read-only mode. You can still view, select, and scroll through the content, but no input events will be sent to the running application."
        }
        "合并" => "Merge",
        "同时在 IntelliJ IDEA 中打开" => "Also open in IntelliJ IDEA",
        "同步" => "Sync",
        "说明" => "Description",
        "标签说明（可选）" => "Tag message (optional)",
        "切换到新分支" => "Switch to the new branch",
        "包含未跟踪的文件" => "Include untracked files",
        "名称" => "Name",
        "后端" => "Backend",
        "启动" => "Start",
        "启动服务" => "Start Service",
        "固定文件" => "Pin File",
        "在 Chrome 中打开" => "Open in Chrome",
        "在访达中显示" => "Reveal in Finder",
        "基准 · 阶段 1" => "Base · stage 1",
        "填入草稿" => "Insert Draft",
        "复制" => "Copy",
        "复制内容后，这里会显示剪贴板历史。" => {
            "Copy something to start your history."
        }
        "置顶窗口" => "Pin Window",
        "取消置顶" => "Unpin Window",
        "取消窗口置顶" => "Unpin the window",
        "保持窗口置顶" => "Keep the window on top",
        "暂停记录剪贴板历史" => "Pause clipboard recording",
        "记录新的剪贴板内容" => "Record new clipboard entries",
        "无法写入剪贴板。" => "Could not write to the clipboard.",
        "复制名称" => "Copy Name",
        "复制相对路径" => "Copy Relative Path",
        "复制路径" => "Copy Path",
        "外观" => "Appearance",
        "无法应用字体设置。" => "Could not apply the font settings.",
        "无法应用外观设置" => "Could not apply the appearance settings.",
        "无法访问偏好设置目录" => "Could not access the preferences folder.",
        "其他窗口正在保存外观设置" => {
            "Another window is saving the appearance settings."
        }
        "字体" => "Font family",
        "字体…" => "Fonts…",
        "字号" => "Size",
        "完成" => "Done",
        "提交已修订" => "Commit amended",
        "标签已推送" => "Tag pushed",
        "无法打开 Git 确认窗口。" => "Unable to open the Git confirmation.",
        "删除 {}？" => "Drop {}?",
        "删除本地标签 {}？" => "Delete local tag {}?",
        "从当前仓库移除此标签引用。" => {
            "Remove this tag reference from the current repository."
        }
        "完整文件名" => "Full File Name",
        "恢复字体大小" => "Reset Font Size",
        "将差异加入 Codex 上下文" => "Add Diff to Codex Context",
        "就绪" => "Ready",
        "工作树" => "Worktrees",
        "裸仓库" => "Bare repository",
        "请选择工作树" => "Select a worktree",
        "无法读取工作树状态" => "Working tree status unavailable",
        "无法打开 {}。" => "Could not open {}.",
        "工作树目录不可用" => "Worktree directory unavailable",
        "已停止" => "Stopped",
        "已复制" => "Copied",
        "已暂停记录。" => "Recording is paused.",
        "已暂存" => "Staged",
        "已选" => "Selected",
        "已锁定" => "Locked",
        "帮助" => "Help",
        "应用" => "Apply",
        "当前版本" => "Current",
        "当前 / 传入" => "Current / Incoming",
        "当前分支" => "Current branch",
        "分离的 HEAD" => "Detached HEAD",
        "无法打开分支窗口。" => "Could not open the branch window.",
        "切换 Git 分支" => "Switch Git Branch",
        "分支 {} 上的本地改动" => "Local changes on {}",
        "部分路径无法显示，可用储藏一起保留这些改动。" => {
            "Some paths cannot be shown. Use Stash to keep the changes together."
        }
        "提交会包含列表中的所有文件，包括未跟踪文件。" => {
            "Commit includes all listed files, including untracked files."
        }
        "储藏会包含未跟踪文件，并保留条目供你恢复。" => {
            "Stash includes untracked files and keeps the entry for you to restore."
        }
        "创建第一个提交后即可使用储藏。" => {
            "Stash becomes available after the initial commit."
        }
        "提交后切换" => "Commit and Switch",
        "储藏后切换" => "Stash and Switch",
        "提交后继续" => "Commit and Continue",
        "储藏后继续" => "Stash and Continue",
        "已关联本地 {}" => "Linked to {}",
        "尚无本地分支" => "No local branch",
        "跟踪 {}" => "Tracks {}",
        "远程分支" => "Remote branches",
        "有未提交改动" => "Uncommitted changes",
        "从此新建" => "New from Here",
        "合并到…" => "Merge…",
        "筛选分支和标签" => "Filter branches and tags",
        "请选择分支或标签" => "Select a branch or tag",
        "筛选本地与远程分支" => "Filter local and remote branches",
        "选中一个分支后，可以切换、从此新建或合并到其他分支。" => {
            "Select a branch to switch, create or merge."
        }
        "工作区有未提交改动，切换前将提示处理。" => {
            "You will be prompted to handle local changes before switching."
        }
        "当前工作树" => "Current Worktree",
        "当前快捷键不可用，仍可通过「编辑 → 剪贴板历史」打开。" => {
            "The current shortcut is unavailable. You can still open Clipboard History from Edit."
        }
        "当前没有可调整的终端" => "No active terminal",
        "忽略" => "Ignore",
        "恢复终端标签页和 Codex 会话" => "Restore terminal tabs and Codex sessions",
        "恢复默认" => "Restore Default",
        "我的项目    项目工具" => "My Project    Project Tools",
        "仅显示差异的前一部分。" => "Only the first part of this diff is shown.",
        "请选择提交" => "Select a commit",
        "请选择储藏" => "Select a stash",
        "全部文件" => "All files",
        "差异文件" => "Diff file",
        "所有文件夹" => "All folders",
        "打开 Git 工作台" => "Open Git Workbench",
        "打开 Shell" => "Open a shell",
        "打开工作区" => "Launch Workspace",
        "打开文件" => "Open File",
        "打开终端配置…" => "Open Terminal Configuration…",
        "打开项目工作区" => "Open Project Workspace",
        "打开项目工作区…" => "Open Project Workspace…",
        "抓取" => "Fetch",
        "抓取地址" => "Fetch URL",
        "拉取 · 仅快进" => "Pull · Fast-forward only",
        "创建储藏" => "Save Stash",
        "回退" => "Revert",
        "删除储藏" => "Drop",
        "回退此提交？" => "Revert this commit?",
        "暂无储藏条目" => "No stash entries",
        "管理远程仓库…" => "Manage Remotes…",
        "远程仓库" => "Remote",
        "尚未配置远程仓库" => "No remotes configured",
        "尚未配置上游分支" => "No upstream configured",
        "与上次抓取的上游分支比较" => "Compare with the last fetched upstream",
        "检查发布…" => "Review Publish…",
        "检查推送…" => "Review Push…",
        "推送前检查远程目标和提交内容" => {
            "Check the remote destination and review the commits before pushing"
        }
        "分支 · {}" => "Branch · {}",
        "上游 · {}" => "Upstream · {}",
        "推送到 {}" => "Push to {}",
        "从 {} 拉取" => "Pull from {}",
        "拣选" => "Cherry-pick",
        "拣选此提交？" => "Cherry-pick this commit?",
        "按键名筛选" => "Filter by key",
        "推送" => "Push",
        "推送地址" => "Push URL",
        "推送标签" => "Push Tag",
        "提交" => "Commit",
        "提交差异" => "Commit diff",
        "清除提交搜索" => "Clear commit search",
        "暂无提交" => "No commits",
        "搜索提交" => "Search commits",
        "搜索文件历史" => "Search file history",
        "搜索项目" => "Search Project",
        "搜索项目…" => "Search Project…",
        "撤销" => "Undo",
        "增大字体" => "Increase Font Size",
        "放弃" => "Discard",
        "文件" => "File",
        "文件    Git    项目工具" => "Files    Git    Project Tools",
        "显示此文件的提交历史" => "Show the history of this file",
        "显示最后修改光标所在行的人" => "Show who last changed the line at the cursor",
        "返回列表" => "Back to List",
        "返回提交列表" => "Back to Commits",
        "文件历史" => "File History",
        "文件名或路径" => "File name or path",
        "无法打开外观设置窗口" => "Could not open appearance settings.",
        "文件夹颜色" => "Folder Color",
        "文件树" => "File Tree",
        "文件树配色" => "File Tree Colors",
        "文件树配色…" => "File Tree Colors…",
        "文本" => "Text",
        "新建" => "New",
        "新建 Codex 会话" => "Start New Codex Session",
        "恢复项目 Codex 会话" => "Resume Project Codex Session",
        "无法启动 Codex 终端。" => "Unable to start the Codex terminal.",
        "无法启动 Shell" => "Unable to start the shell.",
        "无法移动终端标签页" => "Unable to move the terminal tab.",
        "选择历史会话…" => "Choose Session…",
        "恢复最近的会话" => "Resume Most Recent Session",
        "新建分支" => "New Branch",
        "新建文件…" => "New File…",
        "新建文件夹…" => "New Folder…",
        "新建标签页" => "New Tab",
        "无法写入剪贴板" => "Could not write to clipboard",
        "无法打开终端配置" => "Cannot open terminal configuration",
        "无法读取记录" => "Cannot read history",
        "无法预览图片" => "Image preview unavailable",
        "显示" => "View",
        "显示 Git 工作台" => "Show Git Workbench",
        "显示全部" => "Show All",
        "显示项目文件" => "Show Project Files",
        "暂停" => "Pause",
        "暂存" => "Stage",
        "取消暂存" => "Unstage",
        "请选择改动文件" => "Select a changed file",
        "将此路径加入仓库的 .gitignore" => "Add this path to the repository’s .gitignore",
        "忽略选中项（{}）" => "Ignore Selected ({})",
        "取消选中项的暂存（{}）" => "Unstage Selected ({})",
        "暂存选中项（{}）" => "Stage Selected ({})",
        "更改…" => "Change…",
        "最小化" => "Minimize",
        "最近" => "Recent",
        "最近文件" => "Recent Files",
        "服务" => "Services",
        "未保存" => "Unsaved",
        "未暂存" => "Unstaged",
        "远程跟踪" => "Remote-tracking",
        "暂无分支或标签" => "No branches or tags",
        "本地" => "Local",
        "本地仓库" => "Local repository",
        "提交说明" => "Commit message",
        "修订上次提交" => "Amend Last Commit",
        "修订提交" => "Amend Commit",
        "包含已暂存的改动" => "Include staged changes",
        "仅修改说明" => "Message only",
        "已检查远程仓库" => "Remotes checked",
        "正在验证并修订…" => "Verifying and amending…",
        "正在检查远程仓库…" => "Checking remotes…",
        "正在加载审查内容…" => "Loading review…",
        "本地分支" => "Local branches",
        "远程跟踪分支" => "Remote-tracking branches",
        "构建任务" => "Build Tasks",
        "查找" => "Find",
        "查找…" => "Find...",
        "查找上一项" => "Find Previous",
        "查找下一项" => "Find Next",
        "查看改动…" => "Review Changes…",
        "标签" => "Tag",
        "标签页" => "Tabs",
        "正在停止…" => "Stopping…",
        "正在启动…" => "Starting…",
        "正在恢复…" => "Restoring…",
        "查找文件（⌘1）" => "Find a file (⌘1)",
        "搜索文件内容（⌘2）" => "Search file contents (⌘2)",
        "区分大写和小写字母" => "Distinguish uppercase and lowercase letters",
        "使用 ripgrep 正则表达式语法" => "Use ripgrep regular expression syntax",
        "通过相对项目根目录的文件夹路径指定范围" => {
            "Filter by a folder path relative to the project root"
        }
        "快速终端" => "Quick Terminal",
        "无法新建标签页" => "Cannot Create New Tab",
        "快速终端不支持标签页。" => "Tabs aren't supported in the Quick Terminal.",
        "正在扫描文件…" => "Scanning files…",
        "正在搜索…" => "Searching…",
        "正在检测命令…" => "Detecting commands…",
        "正在读取…" => "Loading…",
        "正在重启…" => "Restarting…",
        "此范围内没有提交" => "No commits in this range",
        "没有匹配的分支" => "No matching branches",
        "没有匹配的引用" => "No matching refs",
        "没有匹配的提交" => "No matching commits",
        "没有可显示的差异。" => "No diff to display.",
        "没有文本差异" => "No text differences",
        "浏览…" => "Browse…",
        "清空剪贴板历史？" => "Clear Clipboard History?",
        "清空历史" => "Clear History",
        "清空历史…" => "Clear History…",
        "清除" => "Clear",
        "源码" => "Source",
        "界面" => "Interface",
        "当前快捷键" => "Current shortcut",
        "界面语言" => "Language",
        "确定" => "OK",
        "确认" => "Confirm",
        "移到废纸篓" => "Move to Trash",
        "移动并更新" => "Move and Update",
        "请先保存当前文件的修改，再移动并更新引用。" => {
            "Save your changes before updating file references."
        }
        "移动文件并更新引用？" => "Move and update references?",
        "将更新的文件" => "Files to update",
        "移除" => "Remove",
        "删除这台 Mac 上保存的所有剪贴板记录。" => {
            "Remove all the saved clipboard entries from this Mac."
        }
        "稍后" => "Later",
        "窗口" => "Window",
        "应用区域" => "Area",
        "保存中…" => "Saving…",
        "背景" => "Background",
        "十六进制色值" => "Hex Color",
        "自定义" => "Custom",
        "跟随终端" => "Follow Terminal",
        "石墨灰" => "Graphite",
        "午夜蓝" => "Midnight Blue",
        "纸白" => "Paper",
        "请输入六位十六进制颜色值" => "Enter a six-digit hexadecimal color.",
        "窗口背景" => "Window Background",
        "无法检查端口。" => "Unable to check the port.",
        "端口已被占用" => "Port already in use",
        "符号" => "Symbols",
        "跳转至此文件中的声明" => "Go to a declaration in this file",
        "未找到声明" => "No declarations found",
        "环境变量" => "Environment Keys",
        "此文件中缺失" => "Missing from this file",
        "筛选分支" => "Filter branches",
        "筛选文件" => "Filter files",
        "粘贴" => "Paste",
        "粘贴选区" => "Paste Selection",
        "纯文本" => "Plain text",
        "终端" => "Terminal",
        "终端只读" => "Terminal Read-only",
        "结果" => "Result",
        "继续" => "Continue",
        "编辑" => "Edit",
        "磁盘上的文件已更改，编辑器中的文字仍保留。" => {
            "This file changed on disk. Your editor text is still here."
        }
        "对比…" => "Compare…",
        "无法读取磁盘文件。{}" => "Could not read the file on disk. {}",
        "保存（按住 ⌥ 点击可另存副本）" => "Save (Option-click to save a copy)",
        "副本" => "copy",
        "正在保存，请稍候" => "Saving. Please wait.",
        "已恢复未保存的更改，原文件未改动。" => {
            "Unsaved edits recovered. The original file is unchanged."
        }
        "无法读取编辑恢复记录，原件已保留。" => {
            "Unable to read the saved draft. The checkpoint was preserved."
        }
        "请先完成输入法组词" => "Finish composing text first.",
        "无法读取编辑内容，未保存" => {
            "Cannot read the editor text. No changes were saved."
        }
        "已保存" => "Saved",
        "保存后需要核对文件" => "Review the saved file",
        "在访达中显示保留的文件" => "Show Retained File in Finder",
        "无法定位保留的文件。{}" => "Could not locate the retained file. {}",
        "保存失败。{}" => "Could not save the file. {}",
        "文档已更改，请重新选择副本位置。" => {
            "The document changed. Choose a destination again."
        }
        "文件已存在。请选择未使用的副本名称。" => {
            "That file already exists. Choose a new name for the copy."
        }
        "已保存副本 {}，当前文件仍保留编辑内容。" => {
            "Saved a copy to {}. Your edits are still open."
        }
        "未能确认副本保存成功。{}" => "Could not confirm that the copy was saved. {}",
        "磁盘版本" => "On Disk",
        "保存前查看改动" => "Review Before Saving",
        "磁盘版本 → 编辑器" => "On Disk → Editor",
        "无法打开比较窗口" => "Could not open comparison window",
        "打开文件后，磁盘版本已更改。请在重新加载前检查差异。" => {
            "This file changed on disk after you opened it. Review the differences before reloading."
        }
        "文档已更改。请关闭此预览后重新查看。" => {
            "The document changed. Close this preview and review it again."
        }
        "保存对 {} 的改动？" => "Save changes to {}?",
        "保存并暂存" => "Save and Stage",
        "保存并忽略" => "Save and Ignore",
        "保存并查看" => "Save and Review",
        "保存并打开冲突" => "Save and Open Conflict",
        "无法打开保存确认窗口。" => "Unable to open the save confirmation.",
        "文件已保存，Git 状态已更改，请重新检查。" => {
            "File saved. Git state changed. Review the changes again."
        }
        "编辑器" => "Editor",
        "缩小字体" => "Decrease Font Size",
        "适应窗口" => "Fit to Window",
        "缩放" => "Zoom",
        "自动" => "Automatic",
        "自定义颜色…" => "Custom Color…",
        "范围" => "In",
        "解决冲突" => "Resolve Conflict",
        "解决冲突…" => "Resolve…",
        "记录" => "Record",
        "设置…" => "Preferences…",
        "请同时按下 Control、Option 或 Command 之一以及另一个按键。" => {
            "Include Control, Option, or Command and another key."
        }
        "按下新的快捷键组合，或按 Esc 取消。" => {
            "Press the new combination. Press Esc to cancel."
        }
        "请选择文本文件" => "Choose a text file",
        "跟踪并切换" => "Track & Switch",
        "跟随系统" => "Follow System",
        "跳到选区" => "Jump to Selection",
        "轻量标签" => "Lightweight tag",
        "运行" => "Run",
        "运行中" => "Running",
        "检查改动块还原" => "Review Hunk Restore",
        "检查文件还原" => "Review File Restore",
        "将还原显示的未暂存改动块，并保留其他改动。" => {
            "This reverses the displayed unstaged hunk and preserves other changes."
        }
        "将从索引还原文件，并保留已暂存的改动。" => {
            "This restores the file from the index and preserves staged changes."
        }
        "还原改动块" => "Restore Hunk",
        "还原文件" => "Restore File",
        "还原文件…" => "Restore File…",
        "退出 BASIC-R" => "Quit BASIC-R",
        "退出并关闭所有窗口" => "Quit and Close All Windows",
        "退出并保留窗口" => "Quit and Keep Windows",
        "选择仓库…" => "Choose Repository…",
        "选择文件夹…" => "Choose Folder…",
        "自动 · 选择模块" => "Automatic · Choose a module",
        "暂不配置" => "Leave unconfigured",
        "项目选择器中输入的命令" => "Command entered in the picker",
        "配置没有改动。" => "No configuration changes.",
        "无法打开配置审查窗口" => "Unable to open the configuration review window",
        "建议命令" => "Suggested commands",
        "每条命令占一行，请勿输入控制字符。" => {
            "Enter each command on a single line without control characters."
        }
        "选择项目" => "Choose a project",
        "配色方式" => "Color Style",
        "重做" => "Redo",
        "重启" => "Restart",
        "重命名" => "Rename",
        "分支操作 ⌄" => "Branch Actions ⌄",
        "设置上游分支" => "Set Upstream",
        "将此分支合并到当前检出的分支。" => {
            "Merge this branch into the current checkout."
        }
        "Git 会检查此分支是否已合并。" => {
            "Git will check that the branch has been merged."
        }
        "重命名…" => "Rename…",
        "重命名分支" => "Rename Branch",
        "重复" => "Duplicate",
        "压缩为 ZIP" => "Compress to ZIP",
        "解压到当前目录" => "Extract Here",
        "归档" => "Archive",
        "所选文件有未保存的更改，请先保存再压缩。" => {
            "Save changes to the selected files before compressing."
        }
        "重新加载" => "Reload",
        "重新打开 BASIC-R 后，语言设置生效。" => {
            "Language changes take effect after restarting BASIC-R."
        }
        "重新加载配置" => "Reload Configuration",
        "附注标签" => "Annotated tag",
        "隐藏 BASIC-R" => "Hide BASIC-R",
        "隐藏其他应用" => "Hide Others",
        "隐藏查找栏" => "Hide Find Bar",
        "项目" => "Project",
        "项目工具" => "Project Tools",
        "预览" => "Preview",
        "预览已截断" => "Preview truncated",
        "颜色" => "Color",
        "默认" => "Default",
        "（无标题）" => "(no subject)",
        "项目文件夹已不可用。" => "The project folder is no longer available.",
        "请先完成输入" => "Finish typing first",
        "配置已更改，请重新选择项目" => {
            "Configuration changed. Select the project again."
        }
        "请先保存配置编辑并关闭其他配置审查窗口" => {
            "Save your configuration edits and close other configuration reviews first."
        }
        "在对应窗格点「启动」时，会执行 {} 中的命令。" => {
            "Commands from {} run when you click Start in their panes."
        }
        "识别出的服务可在「项目工具」中点击启动。" => {
            "Detected services run when you click Start in Project Tools."
        }
        "命令在项目目录中执行。留空时，可按需打开 Shell。" => {
            "Commands run from the project folder. Leave a command blank to open a shell on demand."
        }
        "恢复上次 Codex 会话" => "Continue the last Codex session",
        "生成工作区配置…" => "Generate Workspace Configuration…",
        "处理中…" => "Working…",
        "未找到项目，请浏览文件夹" => "No projects found. Browse for a folder.",
        "请先保存配置文件中的编辑" => {
            "Save your edits to the configuration file first."
        }
        "已保存项目配置" => "Project configuration saved",
        "生成工作区配置" => "Generate Workspace Configuration",
        "本机常用路径未找到工具：{}" => "Not found in local paths: {}",
        "保留现有配置" => "Keep existing",
        "未检测到启动命令" => "No start command detected",
        "请使用小于 64 KB 的普通工作区配置文件。" => {
            "Use a regular workspace configuration file under 64 KB."
        }
        "请提供前端、后端或任务命令。" => {
            "Provide a frontend, backend, or task command."
        }
        "服务命令必须是单行文本且不超过 64 KiB" => {
            "Service commands must be on a single line and no longer than 64 KiB."
        }
        "最多可配置 64 项任务，每项名称唯一，命令占一行。" => {
            "Use up to 64 named tasks with unique names and single-line commands."
        }
        "请为每个服务使用 localhost、127.0.0.1 或 ::1 上的 HTTP 或 HTTPS 地址。" => {
            "Use an HTTP or HTTPS URL on localhost, 127.0.0.1, or ::1 for each service."
        }
        "请使用 JSON 对象作为工作区配置。" => {
            "Use a JSON object in the workspace configuration."
        }
        "请至少选择一个命令或任务。" => "Select at least one command or task.",
        "磁盘上的配置已更改。请关闭此预览并重新生成。" => {
            "The configuration changed on disk. Close this preview and generate it again."
        }
        "自动 ▾" => "Automatic ▾",
        "保持未配置 ▾" => "Leave unset ▾",
        "已选择 ▾" => "Selected ▾",
        "保持未配置" => "Leave unset",
        "安全键盘输入" => "Secure Keyboard Entry",
        "命令面板" => "Command Palette",
        "执行命令…" => "Execute a command…",
        "没有匹配的命令" => "No matching commands",
        "更改标签页标题…" => "Change Tab Title...",
        "更改终端标题…" => "Change Terminal Title...",
        "更改终端标题" => "Change Terminal Title",
        "更改标签页标题" => "Change Tab Title",
        "留空可恢复默认。" => "Leave blank to restore the default.",
        "命令不可用" => "Command unavailable",
        "偏好设置未保存" => "Preferences not saved",
        "向右拆分" => "Split Right",
        "向左拆分" => "Split Left",
        "向下拆分" => "Split Down",
        "向上拆分" => "Split Up",
        "缩放分屏" => "Zoom Split",
        "选择上一个分屏" => "Select Previous Split",
        "选择下一个分屏" => "Select Next Split",
        "选择分屏" => "Select Split",
        "选择上方分屏" => "Select Split Above",
        "选择下方分屏" => "Select Split Below",
        "选择左侧分屏" => "Select Split Left",
        "选择右侧分屏" => "Select Split Right",
        "调整分屏大小" => "Resize Split",
        "均分窗格" => "Equalize Splits",
        "向上移动分隔线" => "Move Divider Up",
        "向下移动分隔线" => "Move Divider Down",
        "向左移动分隔线" => "Move Divider Left",
        "向右移动分隔线" => "Move Divider Right",
        "新建窗口" => "New Window",
        "关闭所有窗口" => "Close All Windows",
        "关闭所有窗口？" => "Close All Windows?",
        "项目活动已变化，请重新长按关闭。" => {
            "Project activity changed. Hold again to close."
        }
        "关闭窗口？" => "Close Window?",
        "所有终端会话都将终止。" => "All terminal sessions will be terminated.",
        "此窗口中的所有终端会话都将终止。" => {
            "All terminal sessions in this window will be terminated."
        }
        _ => label,
    }
}
#[test]
fn git_list_names_and_path_actions() {
    for (name, translated) in [
        ("分支列表", "Branch list"),
        ("分支和标签", "Branches and tags"),
        ("改动文件", "Changed files"),
        ("提交历史", "Commit history"),
        ("储藏条目", "Stash entries"),
        ("提交记录", "Commits"),
        ("工作树", "Worktrees"),
        ("保存抓取地址", "Save fetch URL"),
        ("保存推送地址", "Save push URL"),
    ] {
        assert_eq!(english(name), translated);
    }
    let path = "中文/{} 选择 😀.txt";
    for (template, verb) in [("选择 {}", "Select"), ("取消选择 {}", "Deselect")] {
        assert_eq!(
            english(template).replacen("{}", path, 1),
            format!("{verb} {path}")
        );
    }
}

#[test]
fn tag_stash_and_document_actions() {
    for (label, translation) in [
        (
            "{} 已有一个内容不同的同名标签。",
            "{} already has a different tag with this name.",
        ),
        ("{} 已有此标签。", "This tag is already on {}."),
        ("{} 的储藏改动", "Stashed Changes for {}"),
        ("删除 {}？", "Drop {}?"),
        ("点击切换图标样式", "Click to cycle through icon variants"),
        (
            "磁盘上的文件已更改，编辑器中的文字仍保留。",
            "This file changed on disk. Your editor text is still here.",
        ),
        ("对比…", "Compare…"),
    ] {
        assert_eq!(english(label), translation);
    }
}
#[test]
fn menu_and_settings() {
    assert_eq!(english("剪贴板历史"), "Clipboard History");
    assert_eq!(english("界面语言"), "Language");
    assert_eq!(english("English"), "English");
}

#[test]
fn launcher_review_and_project_tools_labels() {
    assert_eq!(english_service_button("打开 Shell"), "Open Shell");
    for (zh, en) in [
        ("前端本地地址", "Frontend local URL"),
        ("后端本地地址", "Backend local URL"),
        ("打开服务页面", "Open Service Page"),
        (
            "在项目文件夹打开 Shell",
            "Open a shell in the project folder",
        ),
        ("重启正在运行的命令", "Restart the running command"),
        ("生成工作区配置…", "Generate Workspace Configuration…"),
        ("生成工作区配置", "Generate Workspace Configuration"),
        ("打开工作区", "Launch Workspace"),
        ("打开 Shell", "Open a shell"),
        ("恢复上次 Codex 会话", "Continue the last Codex session"),
        (
            "恢复终端标签页和 Codex 会话",
            "Restore terminal tabs and Codex sessions",
        ),
        (
            "在对应窗格点「启动」时，会执行 {} 中的命令。",
            "Commands from {} run when you click Start in their panes.",
        ),
        (
            "识别出的服务可在「项目工具」中点击启动。",
            "Detected services run when you click Start in Project Tools.",
        ),
        (
            "命令在项目目录中执行。留空时，可按需打开 Shell。",
            "Commands run from the project folder. Leave a command blank to open a shell on demand.",
        ),
        ("本机常用路径未找到工具：{}", "Not found in local paths: {}"),
        ("未检测到启动命令", "No start command detected"),
        ("保留现有配置", "Keep existing"),
        ("分屏显示全部服务", "Show all services"),
        (
            "请在上方启动服务或打开 Shell。",
            "Start a service or open a shell above.",
        ),
        ("构建产物（{}）", "Build Artifacts ({})"),
        ("已达到扫描上限", "Scan limit reached"),
        ("未找到构建产物。", "No build artifacts found."),
        (
            "任务结束后自动刷新产物。",
            "Artifacts refresh when the task finishes.",
        ),
        ("拖拽复制", "Drag to copy"),
    ] {
        assert_eq!(english(zh), en);
    }
}

#[test]
fn workspace_configuration_errors_preserve_unknown_diagnostics() {
    use workbench_services::configuration::Commands;
    for (data, zh, en) in [
        (
            r#"{}"#,
            "请提供前端、后端或任务命令。",
            "Provide a frontend, backend, or task command.",
        ),
        (
            r#"{"frontend":"run","serviceURLs":{"frontend":"https://example.com"}}"#,
            "请为每个服务使用 localhost、127.0.0.1 或 ::1 上的 HTTP 或 HTTPS 地址。",
            "Use an HTTP or HTTPS URL on localhost, 127.0.0.1, or ::1 for each service.",
        ),
        (
            r#"{"tasks":[{"name":"test","command":"one"},{"name":"test","command":"two"}]}"#,
            "最多可配置 64 项任务，每项名称唯一，命令占一行。",
            "Use up to 64 named tasks with unique names and single-line commands.",
        ),
    ] {
        let error = Commands::decode(data.as_bytes()).unwrap_err();
        assert_eq!(workspace_error(error), tr(zh));
        assert_eq!(english(zh), en);
    }
    let error = std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "配置已在磁盘上更改，请关闭预览并重新生成",
    );
    let changed = "磁盘上的配置已更改。请关闭此预览并重新生成。";
    assert_eq!(workspace_error(error), tr(changed));
    assert_eq!(
        english(changed),
        "The configuration changed on disk. Close this preview and generate it again."
    );
    assert_eq!(
        workspace_error(std::io::Error::other("path/foo.json: IO error")),
        "path/foo.json: IO error"
    );
}
