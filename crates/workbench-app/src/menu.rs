use super::*;
use ghostty_host::TerminalCommand;
use workbench_core::split::Side;

actions!(
    workbench,
    [
        DockWindow,
        DockTab,
        QuickTerminal,
        ToggleVisibility,
        FloatWindow,
        SaveLevel,
        BringFront,
        DefaultSize,
        SplitRight,
        SplitLeft,
        SplitDown,
        SplitUp,
        ZoomSplit,
        PrevSplit,
        NextSplit,
        SelectUp,
        SelectDown,
        SelectLeft,
        SelectRight,
        EqualSplits,
        ResizeUp,
        ResizeDown,
        ResizeLeft,
        ResizeRight,
        TabTitle,
        TerminalTitle,
        CommandPalette,
        TerminalReadOnly,
        Inspector,
        Settings,
        SecureKeyboard,
        MakeDefaultTerminal,
        ClipboardHistory,
        PasteSelection,
        FindSelected,
        JumpSelection,
        HideFind,
        CodexSession,
        CloseTab,
        CloseGroup,
        CloseAll,
        NewWindow,
        NewPage,
        Page3,
        Page4,
        Page5,
        Page6,
        Page7,
        Page8,
        Page9,
        About,
        CheckUpdates,
        OpenTerminalConfig,
        ReloadConfig,
        HideApp,
        HideOthers,
        ShowAll,
        AlternateQuit,
        OpenProject,
        SearchProject,
        UndoEdit,
        RedoEdit,
        CutText,
        CopyText,
        PasteText,
        SelectText,
        Larger,
        Smaller,
        ActualSize,
        Minimize,
        Zoom,
        GhosttyDocs
    ]
);

pub(super) fn reserve(pane: &Pane) {
    pane.view.reserve_action::<FindSelected>();
    pane.view.reserve_action::<JumpSelection>();
    pane.view.reserve_action::<HideFind>();
    pane.view.reserve_action::<SplitRight>();
    pane.view.reserve_action::<SplitLeft>();
    pane.view.reserve_action::<SplitDown>();
    pane.view.reserve_action::<SplitUp>();
    pane.view.reserve_action::<ZoomSplit>();
    pane.view.reserve_action::<PrevSplit>();
    pane.view.reserve_action::<NextSplit>();
    pane.view.reserve_action::<SelectUp>();
    pane.view.reserve_action::<SelectDown>();
    pane.view.reserve_action::<SelectLeft>();
    pane.view.reserve_action::<SelectRight>();
    pane.view.reserve_action::<EqualSplits>();
    pane.view.reserve_action::<ResizeUp>();
    pane.view.reserve_action::<ResizeDown>();
    pane.view.reserve_action::<ResizeLeft>();
    pane.view.reserve_action::<ResizeRight>();
    pane.view.reserve_action::<CommandPalette>();
    pane.view.reserve_action::<Settings>();
    pane.view.reserve_action::<ClipboardHistory>();
    pane.view.reserve_action::<PasteSelection>();
    pane.view.reserve_action::<CloseTab>();
    pane.view.reserve_action::<CloseGroup>();
    pane.view.reserve_action::<CloseAll>();
    pane.view.reserve_action::<NewWindow>();
    pane.view.reserve_action::<QuickTerminal>();
    pane.view.reserve_action::<Inspector>();
    pane.view.reserve_action::<NewPage>();
    pane.view.reserve_action::<Page3>();
    pane.view.reserve_action::<Page4>();
    pane.view.reserve_action::<Page5>();
    pane.view.reserve_action::<Page6>();
    pane.view.reserve_action::<Page7>();
    pane.view.reserve_action::<Page8>();
    pane.view.reserve_action::<Page9>();
    pane.view.reserve_action::<CheckUpdates>();
    pane.view.reserve_action::<ReloadConfig>();
    pane.view.reserve_action::<Minimize>();
    pane.view.reserve_action::<HideApp>();
    pane.view.reserve_action::<HideOthers>();
    pane.view.reserve_action::<Larger>();
    pane.view.reserve_action::<Smaller>();
    pane.view.reserve_action::<ActualSize>();
}

type Shortcut = (
    isize,
    Option<&'static str>,
    &'static str,
    &'static std::ffi::CStr,
    &'static dyn gpui::Action,
);
fn menu_shortcuts() -> [Shortcut; 50] {
    [
        (
            0,
            None,
            tr("检查更新…"),
            c"check_for_updates",
            &CheckUpdates,
        ),
        (0, None, tr("设置…"), c"open_config", &Settings),
        (0, None, tr("重新加载配置"), c"reload_config", &ReloadConfig),
        (0, None, tr("退出 BASIC-R"), c"quit", &Quit),
        (1, None, tr("新建窗口"), c"new_window", &NewWindow),
        (1, None, tr("新建标签页"), c"new_tab", &NewPage),
        (1, None, tr("关闭"), c"close_surface", &CloseWindow),
        (1, None, tr("关闭标签页"), c"close_tab", &CloseTab),
        (1, None, tr("关闭窗口"), c"close_window", &CloseGroup),
        (1, None, tr("关闭所有窗口"), c"close_all_windows", &CloseAll),
        (1, None, tr("向右拆分"), c"new_split:right", &SplitRight),
        (1, None, tr("向左拆分"), c"new_split:left", &SplitLeft),
        (1, None, tr("向下拆分"), c"new_split:down", &SplitDown),
        (1, None, tr("向上拆分"), c"new_split:up", &SplitUp),
        (2, None, tr("撤销"), c"undo", &UndoEdit),
        (2, None, tr("重做"), c"redo", &RedoEdit),
        (2, None, tr("复制"), c"copy_to_clipboard", &CopyText),
        (2, None, tr("粘贴"), c"paste_from_clipboard", &PasteText),
        (
            2,
            None,
            tr("粘贴选区"),
            c"paste_from_selection",
            &PasteSelection,
        ),
        (2, None, tr("全选"), c"select_all", &SelectText),
        (2, Some(tr("查找")), tr("查找…"), c"start_search", &Find),
        (
            2,
            Some(tr("查找")),
            tr("隐藏查找栏"),
            c"end_search",
            &HideFind,
        ),
        (
            2,
            Some(tr("查找")),
            tr("查找选中的文字"),
            c"search_selection",
            &FindSelected,
        ),
        (
            2,
            Some(tr("查找")),
            tr("跳到选区"),
            c"scroll_to_selection",
            &JumpSelection,
        ),
        (
            2,
            Some(tr("查找")),
            tr("查找下一项"),
            c"navigate_search:next",
            &NextMatch,
        ),
        (
            2,
            Some(tr("查找")),
            tr("查找上一项"),
            c"navigate_search:previous",
            &PreviousMatch,
        ),
        (4, None, tr("缩放分屏"), c"toggle_split_zoom", &ZoomSplit),
        (
            4,
            None,
            tr("选择上一个分屏"),
            c"goto_split:previous",
            &PrevSplit,
        ),
        (
            4,
            None,
            tr("选择下一个分屏"),
            c"goto_split:next",
            &NextSplit,
        ),
        (
            4,
            Some(tr("选择分屏")),
            tr("选择上方分屏"),
            c"goto_split:up",
            &SelectUp,
        ),
        (
            4,
            Some(tr("选择分屏")),
            tr("选择下方分屏"),
            c"goto_split:down",
            &SelectDown,
        ),
        (
            4,
            Some(tr("选择分屏")),
            tr("选择左侧分屏"),
            c"goto_split:left",
            &SelectLeft,
        ),
        (
            4,
            Some(tr("选择分屏")),
            tr("选择右侧分屏"),
            c"goto_split:right",
            &SelectRight,
        ),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("向上移动分隔线"),
            c"resize_split:up,10",
            &ResizeUp,
        ),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("向下移动分隔线"),
            c"resize_split:down,10",
            &ResizeDown,
        ),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("向右移动分隔线"),
            c"resize_split:right,10",
            &ResizeRight,
        ),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("向左移动分隔线"),
            c"resize_split:left,10",
            &ResizeLeft,
        ),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("均分窗格"),
            c"equalize_splits",
            &EqualSplits,
        ),
        (
            4,
            None,
            tr("恢复默认大小"),
            c"reset_window_size",
            &DefaultSize,
        ),
        (3, None, tr("增大字体"), c"increase_font_size:1", &Larger),
        (3, None, tr("缩小字体"), c"decrease_font_size:1", &Smaller),
        (3, None, tr("恢复字体大小"), c"reset_font_size", &ActualSize),
        (
            3,
            None,
            tr("更改终端标题…"),
            c"prompt_surface_title",
            &TerminalTitle,
        ),
        (
            3,
            None,
            tr("更改标签页标题…"),
            c"prompt_tab_title",
            &TabTitle,
        ),
        (
            3,
            None,
            tr("快速终端"),
            c"toggle_quick_terminal",
            &QuickTerminal,
        ),
        (
            4,
            None,
            tr("显示或隐藏所有终端"),
            c"toggle_visibility",
            &ToggleVisibility,
        ),
        (
            4,
            None,
            tr("置顶"),
            c"toggle_window_float_on_top",
            &FloatWindow,
        ),
        (3, None, tr("终端检查器"), c"inspector:toggle", &Inspector),
        (
            3,
            None,
            tr("命令面板"),
            c"toggle_command_palette",
            &CommandPalette,
        ),
        (
            0,
            None,
            tr("安全键盘输入"),
            c"toggle_secure_input",
            &SecureKeyboard,
        ),
    ]
}
pub(super) fn sync_keys(cx: &mut App) {
    if !ghostty_host::titles::take_shortcut_change() {
        return;
    }
    let mut bindings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |command: &std::ffi::CStr, action: &dyn gpui::Action| {
        for key in ghostty_host::titles::action_keys(command) {
            if seen.insert(key.clone())
                && let Ok(binding) =
                    KeyBinding::load(&key, action.boxed_clone(), None, false, None, cx)
            {
                bindings.push(binding);
            }
        }
    };
    for (_, _, _, command, action) in menu_shortcuts() {
        add(command, action);
    }
    add(c"toggle_fullscreen", &ToggleFull);
    for (i, action) in (1..=9).zip([
        &First as &dyn gpui::Action,
        &Second,
        &Page3,
        &Page4,
        &Page5,
        &Page6,
        &Page7,
        &Page8,
        &Page9,
    ]) {
        let command = std::ffi::CString::new(format!("goto_tab:{i}")).unwrap();
        add(&command, action);
    }
    // Workspace and AppKit commands are independent of Ghostty's terminal map.
    bindings.extend([
        KeyBinding::new("ctrl-shift-e", ShowFiles, None),
        KeyBinding::new("ctrl-shift-g", ShowGit, None),
        KeyBinding::new("cmd-s", SaveDocument, None),
        KeyBinding::new("escape", Escape, None),
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-x", CutText, None),
    ]);
    if cfg!(debug_assertions) {
        bindings.push(KeyBinding::new("cmd-shift-i", Info, None));
    }
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
}
pub(super) fn install(engine: &Engine, cx: &mut App) {
    sync_keys(cx);
    cx.on_action(|_: &ToggleVisibility, _| ghostty_host::titles::toggle_visibility());
    cx.on_action(|_: &BringFront, _| ghostty_host::titles::bring_forward());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &AlternateQuit, cx| cx.defer(projects::quit::dispatch_alternate));
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    let about_engine = engine.downgrade();
    cx.on_action(move |_: &About, cx| {
        if let Some(engine) = about_engine.upgrade() {
            about::open(&engine, cx)
        }
    });
    cx.set_global(updates::Session::default());
    cx.on_action(|_: &CheckUpdates, cx| updates::check(cx));
    cx.on_action(|_: &UndoEdit, cx| {
        if !ghostty_host::titles::history_windowless() || !ordinary::undo::dispatch(false, cx) {
            ghostty_host::undo(false)
        }
    });
    cx.on_action(|_: &RedoEdit, cx| {
        if !ghostty_host::titles::history_windowless() || !ordinary::undo::dispatch(true, cx) {
            ghostty_host::undo(true)
        }
    });
    cx.on_action(|_: &GhosttyDocs, cx| cx.open_url("https://ghostty.org/docs"));
    cx.on_action(|_: &MakeDefaultTerminal, cx| {
        ghostty_host::titles::make_default_terminal();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            cx.update(refresh);
        })
        .detach();
    });
    cx.on_action(|_: &SecureKeyboard, cx| {
        ghostty_host::secure::toggle();
        refresh(cx)
    });
    cx.set_dock_menu(vec![
        MenuItem::action(tr("新建窗口"), DockWindow),
        MenuItem::action(tr("新建标签页"), DockTab),
    ]);
    refresh(cx);
}
#[derive(PartialEq)]
struct MenuState {
    secure: bool,
    default_terminal: bool,
    keep_windows: bool,
    quick: bool,
    floating: bool,
}
impl Global for MenuState {}
#[cfg(debug_assertions)]
pub(super) fn check_rebuild(cx: &mut App) {
    let first = ghostty_host::titles::fixture_menu_tags();
    assert!(first >= 20, "missing workbench menus, last index {first}");
    for _ in 0..16 {
        cx.remove_global::<MenuState>();
        refresh(cx);
        assert_eq!(ghostty_host::titles::fixture_menu_tags(), first);
    }
    eprintln!("Dock rebuilds=16 stable_actions=true");
}
pub(super) fn refresh(cx: &mut App) {
    use MenuItem as Item;
    // Reuse the current menu when an activation did not change its state.
    let state = MenuState {
        secure: ghostty_host::secure::selected(),
        keep_windows: ghostty_host::titles::save_terminal_windows(),
        default_terminal: ghostty_host::titles::default_terminal(),
        quick: ghostty_host::titles::quick_visible(),
        floating: ghostty_host::titles::floating(None),
    };
    if cx.try_global::<MenuState>() == Some(&state) {
        return;
    }
    let alternate = if state.keep_windows {
        tr("退出并关闭所有窗口")
    } else {
        tr("退出并保留窗口")
    };
    cx.set_menus([
        Menu::new("BASIC-R").items([
            Item::action(tr("关于 BASIC-R"), About),
            Item::action(tr("检查更新…"), CheckUpdates),
            Item::separator(),
            Item::action(tr("设置…"), Settings),
            Item::separator(),
            Item::action(tr("重新加载配置"), ReloadConfig),
            Item::action(tr("安全键盘输入"), SecureKeyboard).checked(state.secure),
            Item::action(tr("将 BASIC-R 设为默认终端"), MakeDefaultTerminal)
                .disabled(state.default_terminal),
            Item::separator(),
            Item::os_submenu(tr("服务"), SystemMenuType::Services),
            Item::separator(),
            Item::action(tr("隐藏 BASIC-R"), HideApp),
            Item::action(tr("隐藏其他应用"), HideOthers),
            Item::action(tr("显示全部"), ShowAll),
            Item::separator(),
            Item::action(tr("退出 BASIC-R"), Quit),
            Item::action(alternate, AlternateQuit),
        ]),
        Menu::new(tr("文件")).items([
            Item::action(tr("新建窗口"), NewWindow),
            Item::action(tr("新建标签页"), NewPage),
            Item::action(tr("打开项目工作区…"), OpenProject),
            Item::action(tr("显示项目文件"), ShowFiles),
            Item::action(tr("显示 Git 工作台"), ShowGit),
            Item::action(tr("搜索项目…"), SearchProject),
            Item::action(tr("Codex 会话…"), CodexSession),
            Item::separator(),
            Item::action(tr("向右拆分"), SplitRight),
            Item::action(tr("向左拆分"), SplitLeft),
            Item::action(tr("向下拆分"), SplitDown),
            Item::action(tr("向上拆分"), SplitUp),
            Item::separator(),
            Item::action(tr("保存"), SaveDocument),
            Item::action(tr("关闭"), CloseWindow),
            Item::action(tr("关闭标签页"), CloseTab),
            Item::action(tr("关闭窗口"), CloseGroup),
            Item::action(tr("关闭所有窗口"), CloseAll),
        ]),
        Menu::new(tr("编辑")).items([
            Item::action(tr("撤销"), UndoEdit),
            Item::action(tr("重做"), RedoEdit),
            Item::separator(),
            Item::os_action(tr("剪切"), CutText, OsAction::Cut),
            Item::os_action(tr("复制"), CopyText, OsAction::Copy),
            Item::os_action(tr("粘贴"), PasteText, OsAction::Paste),
            Item::action(tr("粘贴选区"), PasteSelection),
            Item::action(tr("剪贴板历史…"), ClipboardHistory),
            Item::os_action(tr("全选"), SelectText, OsAction::SelectAll),
            Item::separator(),
            Item::submenu(Menu::new(tr("查找")).items([
                Item::action(tr("查找…"), Find),
                Item::action(tr("查找下一项"), NextMatch),
                Item::action(tr("查找上一项"), PreviousMatch),
                Item::separator(),
                Item::action(tr("隐藏查找栏"), HideFind),
                Item::separator(),
                Item::action(tr("查找选中的文字"), FindSelected),
                Item::action(tr("跳到选区"), JumpSelection),
            ])),
            Item::separator(),
        ]),
        Menu::new(tr("显示")).items([
            Item::action(tr("恢复字体大小"), ActualSize),
            Item::action(tr("增大字体"), Larger),
            Item::action(tr("缩小字体"), Smaller),
            Item::separator(),
            Item::action(tr("命令面板"), CommandPalette),
            Item::action(tr("更改标签页标题…"), TabTitle),
            Item::action(tr("更改终端标题…"), TerminalTitle),
            Item::action(tr("终端只读"), TerminalReadOnly),
            Item::separator(),
            Item::action(tr("快速终端"), QuickTerminal).checked(state.quick),
            Item::separator(),
            Item::action(tr("终端检查器"), Inspector),
        ]),
        Menu::new(tr("窗口")).items([
            Item::action(tr("最小化"), Minimize),
            Item::action(tr("缩放"), Zoom),
            Item::separator(),
            Item::action(tr("切换全屏"), ToggleFull),
            Item::action(tr("显示或隐藏所有终端"), ToggleVisibility),
            Item::separator(),
            Item::action(tr("缩放分屏"), ZoomSplit),
            Item::action(tr("选择上一个分屏"), PrevSplit),
            Item::action(tr("选择下一个分屏"), NextSplit),
            Item::submenu(Menu::new(tr("选择分屏")).items([
                Item::action(tr("选择上方分屏"), SelectUp),
                Item::action(tr("选择下方分屏"), SelectDown),
                Item::action(tr("选择左侧分屏"), SelectLeft),
                Item::action(tr("选择右侧分屏"), SelectRight),
            ])),
            Item::submenu(Menu::new(tr("调整分屏大小")).items([
                Item::action(tr("均分窗格"), EqualSplits),
                Item::separator(),
                Item::action(tr("向上移动分隔线"), ResizeUp),
                Item::action(tr("向下移动分隔线"), ResizeDown),
                Item::action(tr("向左移动分隔线"), ResizeLeft),
                Item::action(tr("向右移动分隔线"), ResizeRight),
            ])),
            Item::separator(),
            Item::action(tr("恢复默认大小"), DefaultSize),
            Item::separator(),
            Item::action(tr("置顶"), FloatWindow).checked(state.floating),
            Item::action(tr("设为默认"), SaveLevel),
            Item::separator(),
            Item::action(tr("将所有窗口移到前面"), BringFront),
        ]),
        Menu::new(tr("帮助")).items([Item::action(tr("Ghostty 官方文档"), GhosttyDocs)]),
    ]);
    for (group, parent, title, symbol) in [
        (0, None, tr("关于 BASIC-R"), c"info.circle"),
        (0, None, tr("检查更新…"), c"square.and.arrow.down"),
        (0, None, tr("设置…"), c"gear"),
        (
            0,
            None,
            tr("重新加载配置"),
            c"arrow.trianglehead.2.clockwise.rotate.90",
        ),
        (0, None, tr("安全键盘输入"), c"lock.display"),
        (0, None, tr("将 BASIC-R 设为默认终端"), c"star.fill"),
        (1, None, tr("新建窗口"), c"macwindow.badge.plus"),
        (1, None, tr("新建标签页"), c"macwindow"),
        (1, None, tr("向右拆分"), c"rectangle.righthalf.inset.filled"),
        (
            1,
            None,
            tr("向左拆分"),
            c"rectangle.leadinghalf.inset.filled",
        ),
        (1, None, tr("向上拆分"), c"rectangle.tophalf.inset.filled"),
        (
            1,
            None,
            tr("向下拆分"),
            c"rectangle.bottomhalf.inset.filled",
        ),
        (1, None, tr("关闭"), c"xmark"),
        (2, None, tr("粘贴选区"), c"doc.on.clipboard.fill"),
        (2, None, tr("查找"), c"text.page.badge.magnifyingglass"),
        (3, None, tr("增大字体"), c"textformat.size.larger"),
        (3, None, tr("恢复字体大小"), c"textformat.size"),
        (3, None, tr("缩小字体"), c"textformat.size.smaller"),
        (3, None, tr("命令面板"), c"filemenu.and.selection"),
        (3, None, tr("快速终端"), c"apple.terminal"),
        (3, None, tr("更改标签页标题…"), c"pencil.line"),
        (3, None, tr("终端检查器"), c"scope"),
        (3, None, tr("终端只读"), c"eye.fill"),
        (4, None, tr("切换全屏"), c"square.arrowtriangle.4.outward"),
        (4, None, tr("显示或隐藏所有终端"), c"eye"),
        (
            4,
            None,
            tr("缩放分屏"),
            c"arrow.up.left.and.arrow.down.right",
        ),
        (4, None, tr("选择上一个分屏"), c"chevron.backward.2"),
        (4, None, tr("选择下一个分屏"), c"chevron.forward.2"),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("均分窗格"),
            c"inset.filled.topleft.topright.bottomleft.bottomright.rectangle",
        ),
        (4, Some(tr("选择分屏")), tr("选择左侧分屏"), c"arrow.left"),
        (4, Some(tr("选择分屏")), tr("选择右侧分屏"), c"arrow.right"),
        (4, Some(tr("选择分屏")), tr("选择上方分屏"), c"arrow.up"),
        (4, Some(tr("选择分屏")), tr("选择下方分屏"), c"arrow.down"),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("向上移动分隔线"),
            c"arrow.up.to.line",
        ),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("向下移动分隔线"),
            c"arrow.down.to.line",
        ),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("向左移动分隔线"),
            c"arrow.left.to.line",
        ),
        (
            4,
            Some(tr("调整分屏大小")),
            tr("向右移动分隔线"),
            c"arrow.right.to.line",
        ),
        (4, None, tr("置顶"), c"square.filled.on.square"),
    ] {
        ghostty_host::titles::menu_symbol(group, parent, title, symbol);
    }
    for (group, parent, title, command, _) in menu_shortcuts() {
        ghostty_host::titles::bind_menu(group, parent, title, command);
    }
    // These items use AppKit's fixed key equivalents or first-responder
    // validation independently of the Ghostty shortcut display table.
    ghostty_host::titles::bind_menu(0, None, alternate, c"alternate_quit");
    ghostty_host::titles::bind_menu(3, None, tr("终端只读"), c"toggle_readonly");
    ghostty_host::titles::bind_menu(4, None, tr("切换全屏"), c"toggle_fullscreen");
    ghostty_host::titles::bind_menu(5, None, tr("Ghostty 官方文档"), c"help");
    cx.set_global(state);
}
impl Workbench {
    // Keep menu validation and dispatch in sync. A pending text composition
    // must stay in its editor, including when a keyboard shortcut is used.
    pub(super) fn project_commands_available(&self) -> bool {
        self.mode != Mode::Ordinary
            && self.modal.is_none()
            && !self.git.writing
            && !self.editor.saving
            && !self.source.composing()
    }

    fn size_target(&self, w: &Window, cx: &App) -> Option<&Pane> {
        self.focused_terminal(w, cx)
            .or_else(|| self.deck().map(|d| &**d))
            .or_else(|| self.shells.get(self.active).map(|d| &**d))
            .filter(|p| !p.needs_launch())
    }
    pub(super) fn menu_actions(&self, layout: Div, w: &Window, cx: &Context<Self>) -> Div {
        use ghostty_host::titles;
        let primary = !titles::quick_host(w) && self.modal.is_none();
        layout
            .when(primary, |d| {
                d.on_action(cx.listener(|_, _: &FloatWindow, w, cx| {
                    titles::set_floating(w, !titles::floating(Some(w)));
                    cx.defer(refresh);
                }))
                .on_action(cx.listener(|_, _: &SaveLevel, w, _| titles::remember_level(w)))
                .when(
                    self.size_target(w, cx)
                        .is_some_and(|p| titles::default_size(w, p, false)),
                    |d| {
                        d.on_action(cx.listener(|s, _: &DefaultSize, w, cx| {
                            if let Some(p) = s.size_target(w, cx) {
                                titles::default_size(w, p, true);
                            }
                        }))
                    },
                )
            })
            .on_action(cx.listener(|s, _: &UndoEdit, w, cx| {
                if !s.terminal_history_target(w, cx) || !s.undo_terminal(false, w, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|s, _: &RedoEdit, w, cx| {
                if !s.terminal_history_target(w, cx) || !s.undo_terminal(true, w, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|s, _: &SplitRight, w, cx| {
                s.split(splits::Operation::Add(Side::Right), w, cx)
            }))
            .on_action(cx.listener(|s, _: &SplitLeft, w, cx| {
                s.split(splits::Operation::Add(Side::Left), w, cx)
            }))
            .on_action(cx.listener(|s, _: &SplitDown, w, cx| {
                s.split(splits::Operation::Add(Side::Down), w, cx)
            }))
            .on_action(
                cx.listener(|s, _: &SplitUp, w, cx| {
                    s.split(splits::Operation::Add(Side::Up), w, cx)
                }),
            )
            .on_action(
                cx.listener(|s, _: &ZoomSplit, w, cx| s.split(splits::Operation::Zoom, w, cx)),
            )
            .on_action(
                cx.listener(|s, _: &PrevSplit, w, cx| {
                    s.split(splits::Operation::Cycle(true), w, cx)
                }),
            )
            .on_action(cx.listener(|s, _: &NextSplit, w, cx| {
                s.split(splits::Operation::Cycle(false), w, cx)
            }))
            .on_action(cx.listener(|s, _: &SelectUp, w, cx| {
                s.split(splits::Operation::Move(Side::Up), w, cx)
            }))
            .on_action(cx.listener(|s, _: &SelectDown, w, cx| {
                s.split(splits::Operation::Move(Side::Down), w, cx)
            }))
            .on_action(cx.listener(|s, _: &SelectLeft, w, cx| {
                s.split(splits::Operation::Move(Side::Left), w, cx)
            }))
            .on_action(cx.listener(|s, _: &SelectRight, w, cx| {
                s.split(splits::Operation::Move(Side::Right), w, cx)
            }))
            .on_action(
                cx.listener(|s, _: &EqualSplits, w, cx| s.split(splits::Operation::Equal, w, cx)),
            )
            .on_action(cx.listener(|s, _: &ResizeUp, w, cx| {
                s.split(splits::Operation::Resize(Side::Up, 10), w, cx)
            }))
            .on_action(cx.listener(|s, _: &ResizeDown, w, cx| {
                s.split(splits::Operation::Resize(Side::Down, 10), w, cx)
            }))
            .on_action(cx.listener(|s, _: &ResizeLeft, w, cx| {
                s.split(splits::Operation::Resize(Side::Left, 10), w, cx)
            }))
            .on_action(cx.listener(|s, _: &ResizeRight, w, cx| {
                s.split(splits::Operation::Resize(Side::Right, 10), w, cx)
            }))
            .on_action(cx.listener(|s, _: &TabTitle, w, cx| s.change_title(true, w, cx)))
            .on_action(cx.listener(|s, _: &TerminalTitle, w, cx| s.change_title(false, w, cx)))
            .on_action(cx.listener(|s, _: &CommandPalette, w, cx| s.toggle_palette(w, cx)))
            .when(self.can_hide_find(w, cx), |d| {
                d.on_action(cx.listener(|s, _: &HideFind, w, cx| s.hide_find(w, cx)))
            })
            .on_action(cx.listener(|s, _: &Inspector, w, cx| {
                if s.modal.is_none()
                    && let Some(p) = s.inspector_target(w, cx)
                {
                    p.terminal_command(TerminalCommand::Inspector);
                    s.poll_inspectors(w, cx);
                }
            }))
            .on_action(cx.listener(|s, _: &TerminalReadOnly, w, cx| {
                if let Some(p) = s.focused_terminal(w, cx) {
                    p.terminal_command(TerminalCommand::ToggleReadOnly);
                    s.readonly_info = None;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|s, _: &PasteSelection, w, cx| {
                if let Some(p) = s.focused_terminal(w, cx) {
                    p.terminal_command(TerminalCommand::PasteSelection);
                }
            }))
            .on_action(cx.listener(|s, _: &JumpSelection, w, cx| {
                if let Some(p) = s.focused_terminal(w, cx) {
                    p.terminal_command(TerminalCommand::ScrollToSelection);
                }
            }))
            .on_action(cx.listener(|s, _: &FindSelected, w, cx| {
                if s.focused_terminal(w, cx)
                    .is_some_and(Pane::has_terminal_selection)
                {
                    s.open_search(true, w, cx);
                    s.search.find_selected();
                }
            }))
            .on_action(cx.listener(|s, _: &Page3, w, cx| s.select_visible(2, w, cx)))
            .on_action(cx.listener(|s, _: &Page4, w, cx| s.select_visible(3, w, cx)))
            .on_action(cx.listener(|s, _: &Page5, w, cx| s.select_visible(4, w, cx)))
            .on_action(cx.listener(|s, _: &Page6, w, cx| s.select_visible(5, w, cx)))
            .on_action(cx.listener(|s, _: &Page7, w, cx| s.select_visible(6, w, cx)))
            .on_action(cx.listener(|s, _: &Page8, w, cx| s.select_visible(7, w, cx)))
            .on_action(cx.listener(|s, _: &Page9, w, cx| s.select_visible(8, w, cx)))
            .when(!titles::quick_host(w), |d| {
                d.on_action(cx.listener(|s, _: &CloseTab, w, cx| s.close_tab_action(w, cx)))
            })
            .on_action(cx.listener(|s, _: &CloseGroup, w, cx| s.request_close(false, w, cx)))
            .on_action(cx.listener(|s, _: &CloseAll, w, cx| s.request_close(true, w, cx)))
            .on_action(cx.listener(|s, _: &NewWindow, w, cx| s.new_window(false, w, cx)))
            .on_action(cx.listener(|s, _: &NewPage, w, cx| s.new_page(w, cx)))
            .on_action(cx.listener(|s, _: &OpenTerminalConfig, _, cx| s.terminal_config(true, cx)))
            .on_action(cx.listener(|s, _: &ReloadConfig, _, cx| s.terminal_config(false, cx)))
            .on_action(cx.listener(|s, _: &OpenProject, w, cx| {
                if s.modal.is_none() {
                    s.switch(None, w, cx)
                }
            }))
            .when(self.project_commands_available(), |layout| {
                layout
                    .on_action(cx.listener(|s, _: &CodexSession, w, cx| {
                        if s.project_commands_available() {
                            if s.pages.owner.is_some() {
                                s.in_project(cx, |s, w, cx| s.act(Op::ChooseCodex, w, cx));
                            } else {
                                s.select_page(0, w, cx);
                                s.act(Op::ChooseCodex, w, cx);
                            }
                        }
                    }))
                    .on_action(cx.listener(|s, _: &SearchProject, w, cx| {
                        if s.project_commands_available() {
                            s.act(Op::Finder, w, cx)
                        }
                    }))
            })
            .on_action(cx.listener(|_, _: &Minimize, w, _| w.minimize_window()))
            .on_action(cx.listener(|_, _: &Zoom, w, _| w.zoom_window()))
            .on_action(cx.listener(|s, _: &Larger, w, cx| s.zoom_terminal(1, w, cx)))
            .on_action(cx.listener(|s, _: &Smaller, w, cx| s.zoom_terminal(-1, w, cx)))
            .on_action(cx.listener(|s, _: &ActualSize, w, cx| s.zoom_terminal(0, w, cx)))
    }
    pub(super) fn terminal_history_target(&self, w: &Window, cx: &App) -> bool {
        self.focused_terminal(w, cx).is_some()
            || (self.modal.is_none()
                && self.tools.visible
                && !self.tools.tasks_visible
                && self.tools.deck().is_none()
                && self.tools.view.view.focus_handle(cx).is_focused(w))
    }
    pub(super) fn focused_terminal(&self, w: &Window, cx: &App) -> Option<&Pane> {
        if self.modal.is_some() {
            return None;
        }
        if let Some(deck) = self.deck() {
            return deck
                .focused_pane(w, cx)
                .filter(|p| !p.initialization_failed());
        }
        let p = self.tools.service_target(w, cx)?;
        p.view.focus_handle(cx).is_focused(w).then_some(p)
    }
    fn zoom_terminal(&mut self, delta: i8, w: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            return;
        }
        self.sync_split(w, cx);
        let pane = if self.pages.current().is_some() {
            self.pages.current()
        } else if self.tools.visible {
            self.tools.service_target(w, cx)
        } else {
            self.shells.get(self.active).map(|d| &**d)
        };
        if !pane.is_some_and(|p| p.zoom(delta)) {
            self.notice = tr("当前没有可调整的终端").into();
            cx.notify()
        }
    }
}
