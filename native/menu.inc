// GPUI owns the NSMenuItems. Keep only weak keys across menu replacements.
static NSMapTable<NSMenuItem *,NSString *> *wbMenuBindings;

// An ordinary terminal can undo a tab/window operation from a different
// window. Keep GPUI's original delegate and action for dispatch. In a native
// editor or project no window history or action names are exposed.
static NSString *wbHistoryNames[2];
static char wbHistorySplits,wbProjectHistory,wbProjectHistoryAction;
// A project tab uses its own undo manager. Route only explicit menu actions
// to the tab history. A native text responder keeps its editing history.
uint8_t wb_project_history(void *ptr,uint8_t mask){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w)return 0;
    NSNumber *old=objc_getAssociatedObject(w,&wbProjectHistory);
    if(old.unsignedCharValue!=mask)
        objc_setAssociatedObject(w,&wbProjectHistory,mask?@(mask):nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    NSNumber *action=objc_getAssociatedObject(w,&wbProjectHistoryAction);
    if(action)objc_setAssociatedObject(w,&wbProjectHistoryAction,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return action.unsignedCharValue & mask;
}
static BOOL wbProjectHistoryTarget(NSWindow *w,BOOL redo){
    if(!w || w.attachedSheet || [w.firstResponder isKindOfClass:NSTextView.class])return NO;
    NSNumber *mask=objc_getAssociatedObject(w,&wbProjectHistory);
    return (mask.unsignedCharValue & (redo?2:17))!=0;
}
void wb_history_names(const char *undo,const char *redo){
    wbHistoryNames[0]=undo?[NSString stringWithUTF8String:undo]:nil;
    wbHistoryNames[1]=redo?[NSString stringWithUTF8String:redo]:nil;
}
static void wbOrdinaryCommands(NSWindow *w);
void wb_history_splits(void *ptr,uint8_t mask){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w)return;
    wbOrdinaryCommands(w);
    NSNumber *old=objc_getAssociatedObject(w,&wbHistorySplits);
    if(!old || old.unsignedCharValue!=mask)
        objc_setAssociatedObject(w,&wbHistorySplits,@(mask),OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}
bool wb_history_windowless(void){
    return !NSApp.keyWindow && !NSApp.mainWindow && !NSApp.modalWindow;
}
@interface WBWindowUndoRule:NSObject<NSMenuItemValidation>
@property(nonatomic) SEL action;
@property(nonatomic,weak) id target;
@property(nonatomic,copy) NSString *label;
@property(nonatomic) BOOL redo;
@end
@implementation WBWindowUndoRule
- (BOOL)validateMenuItem:(NSMenuItem *)item{
    NSWindow *w=NSApp.keyWindow;
    if(wbProjectHistoryTarget(w,self.redo)){
        BOOL english=[self.label hasPrefix:@"Undo"] || [self.label hasPrefix:@"Redo"];
        NSNumber *history=objc_getAssociatedObject(w,&wbProjectHistory);
        BOOL window=!self.redo && (history.unsignedCharValue & 16);
        NSString *suffix=window?(english?@" New Window":@"新建窗口"):(english?@" Close Tab":@"关闭标签页");
        item.title=[self.label stringByAppendingString:suffix];
        return YES;
    }
    NSNumber *local=objc_getAssociatedObject(w,&wbHistorySplits);
    BOOL terminal=local && [w.firstResponder isKindOfClass:WBTerminal.class] && !w.attachedSheet;
    if(!terminal && !wb_history_windowless()){
        item.title=self.label;
        NSNumber *project=objc_getAssociatedObject(w,&wbProjectHistory);
        if(!w.attachedSheet && ![w.firstResponder isKindOfClass:NSTextView.class] &&
           (project.unsignedCharValue & (self.redo ? 8 : 4)))return YES;
        NSUndoManager *manager=wbResponderHistory(w);
        return self.redo ? manager.canRedo : manager.canUndo;
    }
    BOOL split=terminal && (local.unsignedCharValue&(self.redo?2:1));
    NSString *name=split?nil:wbHistoryNames[self.redo?1:0];
    if(name && ([self.label isEqual:@"撤销"] || [self.label isEqual:@"重做"])){
        static NSDictionary *translated;
        if(!translated)translated=@{@"New Window":@"新建窗口",@"New Tab":@"新建标签页",
            @"Close Tab":@"关闭标签页",@"Close Window":@"关闭窗口",@"Close All Windows":@"关闭所有窗口",
            @"Close Other Tabs":@"关闭其他标签页",@"Close Tabs to the Right":@"关闭右侧标签页"};
        name=translated[name]?:name;
        item.title=terminal?[self.label stringByAppendingString:name]:[NSString stringWithFormat:@"%@ %@",self.label,name];
    }else item.title=name?[NSString stringWithFormat:@"%@ %@",self.label,name]:self.label;
    return split || name.length || (self.redo && wbReopenedHistory(w).canRedo);
}
- (void)wbHistory:(NSMenuItem *)item{
    if(![self validateMenuItem:item])return;
    if([NSApp.keyWindow.firstResponder isKindOfClass:NSTextView.class]){
        wb_undo(self.redo);
        return;
    }
    if(wbProjectHistoryTarget(NSApp.keyWindow,self.redo) && (NSApp.currentEvent.type!=NSEventTypeKeyDown || [NSApp.keyWindow.firstResponder isKindOfClass:WBTerminal.class])){
        NSNumber *history=objc_getAssociatedObject(NSApp.keyWindow,&wbProjectHistory);
        objc_setAssociatedObject(NSApp.keyWindow,&wbProjectHistoryAction,@(self.redo?2:(history.unsignedCharValue & 17)),OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        return;
    }
    [NSApp sendAction:self.action to:self.target from:item];
}
@end
static void wbValidateHistory(NSMenuItem *item,BOOL redo){
    if(!item.action || [item.target isKindOfClass:WBWindowUndoRule.class])return;
    WBWindowUndoRule *rule=[WBWindowUndoRule new];
    rule.action=item.action;
    rule.target=item.target;
    rule.label=item.title;
    rule.redo=redo;
    objc_setAssociatedObject(item,(__bridge void *)WBWindowUndoRule.class,rule,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    item.target=rule;
    item.action=@selector(wbHistory:);
}

// Only applies while the terminal itself is the first responder. Native
// source editors, search controls and previews validate their own Copy item.
@interface WBTerminal (WBMenuValidation) <NSMenuItemValidation>
@end
@implementation WBTerminal (WBMenuValidation)
- (BOOL)validateMenuItem:(NSMenuItem *)item {
    if(item.action==@selector(copy:))return self.surface && !self.passwordInput && ghostty_surface_has_selection(self.surface);
    return YES;
}
@end

// AppKit asks for the current state just before showing a menu. Keep the
// existing GPUI target, action tag and key equivalents. Only the focused
// terminal can supply a selection paste or the read-only checkmark.
typedef NS_ENUM(NSInteger, WBTerminalMenuKind) {
    WBMenuReadOnly, WBMenuPasteSelection, WBMenuSurfaceTitle
};
@interface WBTerminalMenuRule : NSObject <NSMenuItemValidation>
@property(nonatomic) SEL action;
@property(nonatomic,weak) id target;
@property(nonatomic) WBTerminalMenuKind kind;
@end
@implementation WBTerminalMenuRule
- (BOOL)validateMenuItem:(NSMenuItem *)item{
    NSWindow *w=NSApp.keyWindow;
    NSResponder *first=w.firstResponder;
    WBTerminal *terminal=[first isKindOfClass:WBTerminal.class]?(WBTerminal *)first:nil;
    BOOL focused=terminal.surface && terminal.window==w && !w.attachedSheet && !terminal.hiddenOrHasHiddenAncestor;
    if(self.kind==WBMenuSurfaceTitle)return focused;
    if(self.kind==WBMenuReadOnly){
        item.state=focused && terminal.locked?NSControlStateValueOn:NSControlStateValueOff;
        return focused;
    }
    return focused && !terminal.locked && !terminal.hasMarkedText && wbPasteText(wbSelectionBoard(),NO).length;
}
- (void)wbPerformTerminalMenu:(NSMenuItem *)item{
    if([self validateMenuItem:item])[NSApp sendAction:self.action to:self.target from:item];
}
@end
static void wbValidateTerminalItem(NSMenuItem *item,WBTerminalMenuKind kind){
    if(!item.action || [item.target isKindOfClass:WBTerminalMenuRule.class])return;
    WBTerminalMenuRule *rule=[WBTerminalMenuRule new];
    rule.kind=kind;
    rule.action=item.action;
    rule.target=item.target;
    objc_setAssociatedObject(item,(__bridge void *)WBTerminalMenuRule.class,rule,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    item.target=rule;
    item.action=@selector(wbPerformTerminalMenu:);
}
#ifdef WB_FIXTURES
static __weak NSMenuItem *wbReadOnlyMenu,*wbPasteMenu,*wbFullMenu,*wbHelpMenu;
#endif
static int wbPhysicalKey(ghostty_input_key_e key){
    if(key<GHOSTTY_KEY_BACKQUOTE || key>GHOSTTY_KEY_SLASH)return -1;
    for(int code=0;code<128;code++)if(wbMacKeys[code]==key)return code;
    return -1;
}
static NSString *wbMenuKey(ghostty_input_trigger_s trigger){
    if(trigger.tag==GHOSTTY_TRIGGER_UNICODE && trigger.key.unicode && trigger.key.unicode<=0x10ffff)
        return [[[NSString alloc] initWithBytes:&trigger.key.unicode length:4 encoding:NSUTF32LittleEndianStringEncoding] lowercaseString];
    if(trigger.tag!=GHOSTTY_TRIGGER_PHYSICAL)return nil;
    unichar ch=0;
    if(trigger.key.physical>=GHOSTTY_KEY_F1 && trigger.key.physical<=GHOSTTY_KEY_F25){
        ch=NSF1FunctionKey+trigger.key.physical-GHOSTTY_KEY_F1;
        return [NSString stringWithCharacters:&ch length:1];
    }
    switch(trigger.key.physical){
        case GHOSTTY_KEY_ARROW_UP:ch=NSUpArrowFunctionKey;break;
        case GHOSTTY_KEY_ARROW_DOWN:ch=NSDownArrowFunctionKey;break;
        case GHOSTTY_KEY_ARROW_LEFT:ch=NSLeftArrowFunctionKey;break;
        case GHOSTTY_KEY_ARROW_RIGHT:ch=NSRightArrowFunctionKey;break;
        case GHOSTTY_KEY_HOME:ch=NSHomeFunctionKey;break;
        case GHOSTTY_KEY_END:ch=NSEndFunctionKey;break;
        case GHOSTTY_KEY_DELETE:ch=NSDeleteFunctionKey;break;
        case GHOSTTY_KEY_PAGE_UP:ch=NSPageUpFunctionKey;break;
        case GHOSTTY_KEY_PAGE_DOWN:ch=NSPageDownFunctionKey;break;
        case GHOSTTY_KEY_ESCAPE:ch=27;break;
        case GHOSTTY_KEY_ENTER:ch=13;break;
        case GHOSTTY_KEY_TAB:ch=9;break;
        case GHOSTTY_KEY_BACKSPACE:ch=127;break;
        case GHOSTTY_KEY_SPACE:ch=32;break;
        default:break;
    }
    if(ch)return [NSString stringWithCharacters:&ch length:1];
    int code=wbPhysicalKey(trigger.key.physical);
    if(code<0)return nil;
    TISInputSourceRef source=TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
    if(!source)return nil;
    CFDataRef data=TISGetInputSourceProperty(source,kTISPropertyUnicodeKeyLayoutData);
    NSString *key=nil;
    if(data){
        const UCKeyboardLayout *layout=(const UCKeyboardLayout *)CFDataGetBytePtr(data);
        UInt32 dead=0,mods=(trigger.mods&GHOSTTY_MODS_SUPER)?(cmdKey>>8):0;
        UniChar chars[8];UniCharCount count=0;
        if(UCKeyTranslate(layout,code,kUCKeyActionDisplay,mods,LMGetKbdType(),kUCKeyTranslateNoDeadKeysMask,
            &dead,8,&count,chars)==noErr && count==1 && chars[0]>=32)
            key=[NSString stringWithCharacters:chars length:count].lowercaseString;
    }
    CFRelease(source);
    return key;
}
// Translate on the main thread using the same current layout as NSMenu.
typedef struct {
    void *out;
    void (*receive)(void *,const uint8_t *,size_t);
} WBKeySink;
static void wbForwardKey(void *context,ghostty_input_trigger_s trigger) {
    WBKeySink *sink=context;
    NSString *key=wbMenuKey(trigger);
    if(!key.length)return;
    unichar ch=[key characterAtIndex:0];
    BOOL fn=ch>=NSF1FunctionKey && ch<=NSF25FunctionKey;
    if(!(trigger.mods&(GHOSTTY_MODS_CTRL|GHOSTTY_MODS_SUPER|GHOSTTY_MODS_ALT)) && !fn)return;
    if(fn)key=[NSString stringWithFormat:@"f%d",ch-NSF1FunctionKey+1];
    switch(ch){
        case NSUpArrowFunctionKey:key=@"up";break;
        case NSDownArrowFunctionKey:key=@"down";break;
        case NSLeftArrowFunctionKey:key=@"left";break;
        case NSRightArrowFunctionKey:key=@"right";break;
        case NSHomeFunctionKey:key=@"home";break;
        case NSEndFunctionKey:key=@"end";break;
        case NSDeleteFunctionKey:key=@"delete";break;
        case NSPageUpFunctionKey:key=@"pageup";break;
        case NSPageDownFunctionKey:key=@"pagedown";break;
        case 27:key=@"escape";break;
        case 13:key=@"enter";break;
        case 9:key=@"tab";break;
        case 127:key=@"backspace";break;
        case 32:key=@"space";break;
        default:if(ch<32)return;
    }
    NSString *shortcut=[NSString stringWithFormat:@"%@%@%@%@%@",
        trigger.mods&GHOSTTY_MODS_CTRL?@"ctrl-":@"",
        trigger.mods&GHOSTTY_MODS_ALT?@"alt-":@"",
        trigger.mods&GHOSTTY_MODS_SUPER?@"cmd-":@"",
        trigger.mods&GHOSTTY_MODS_SHIFT?@"shift-":@"",key];
    NSData *utf8=[shortcut dataUsingEncoding:NSUTF8StringEncoding];
    if(utf8.length)sink->receive(sink->out,utf8.bytes,utf8.length);
}
static bool wbShortcutsChanged;
bool wb_take_shortcut_change(void){
    bool result=wbShortcutsChanged;
    wbShortcutsChanged=false;
    return result;
}
void wb_action_keys(const char *action,void *out,void (*receive)(void *,const uint8_t *,size_t)){
    WBKeySink sink={out,receive};
    if(wbBaseConfig)ghostty_config_action_keys(wbBaseConfig,action,strlen(action),&sink,wbForwardKey);
}
static void wbSetEquivalent(NSMenuItem *item,NSString *action,ghostty_config_t cfg){
    if(!cfg || !item || !action)return;
    const char *name=action.UTF8String;
    ghostty_input_trigger_s trigger=ghostty_config_trigger(cfg,name,strlen(name));
    NSString *key=wbMenuKey(trigger);
    BOOL physical=key.length && trigger.tag==GHOSTTY_TRIGGER_PHYSICAL;
    NSEventModifierFlags flags=0;
    if(key.length){
        if(trigger.mods&GHOSTTY_MODS_SUPER)flags|=NSEventModifierFlagCommand;
        if(trigger.mods&GHOSTTY_MODS_ALT)flags|=NSEventModifierFlagOption;
        if(trigger.mods&GHOSTTY_MODS_CTRL)flags|=NSEventModifierFlagControl;
        if(trigger.mods&GHOSTTY_MODS_SHIFT)flags|=NSEventModifierFlagShift;
    }
    item.keyEquivalent=key ?: @"";
    item.keyEquivalentModifierMask=flags;
    item.allowsAutomaticKeyEquivalentLocalization=!physical;
    item.allowsAutomaticKeyEquivalentMirroring=!physical;
}
#include "window_menu.inc"
// AppKit accepts Globe-F only for the standard fullscreen selector. Use
// that selector while leaving validation, window choice and the requested
// fullscreen mode with the GPUI action attached to this menu item's tag.
@interface WBFullscreenMenu : NSObject <NSMenuItemValidation>
@property(nonatomic) SEL action;
@property(nonatomic,weak) id target;
@end
@implementation WBFullscreenMenu
- (BOOL)validateMenuItem:(NSMenuItem *)item {
    id target=[NSApp targetForAction:self.action to:self.target from:item];
    return target && (![target respondsToSelector:@selector(validateMenuItem:)] ||
                      [target validateMenuItem:item]);
}
- (void)toggleFullScreen:(NSMenuItem *)item {
    [NSApp sendAction:self.action to:self.target from:item];
}
@end
static void wbFullscreenShortcut(NSMenuItem *item){
    if(![item.target isKindOfClass:WBFullscreenMenu.class]){
        WBFullscreenMenu *rule=[WBFullscreenMenu new];
        rule.action=item.action;
        rule.target=item.target;
        objc_setAssociatedObject(item,(__bridge void *)WBFullscreenMenu.class,rule,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        item.target=rule;
        item.action=@selector(toggleFullScreen:);
    }
    item.keyEquivalent=@"f";
    item.keyEquivalentModifierMask=NSEventModifierFlagFunction;
    // Never claim an unmodified F if AppKit declines the function flag.
    if(!item.keyEquivalentModifierMask)
        item.keyEquivalentModifierMask=NSEventModifierFlagControl|NSEventModifierFlagCommand;
}
void wb_bind_menu(NSInteger index,const char *parent,const char *title,const char *command){
    NSMenuItem *item=wbMenuItem(index,parent,title);
    if(!item){if(testing)fprintf(stderr,"Menu missing %s\n",command);return;}
    if(!strcmp(command,"alternate_quit")){
        NSMenu *menu=item.menu;
        BOOL zh=[item.title hasPrefix:@"退出"];
        for(NSString *title in zh ? @[@"关于 BASIC-R",@"将 BASIC-R 设为默认终端",@"服务"] :
                                    @[@"About BASIC-R",@"Make BASIC-R the Default Terminal",@"Services"]){
            [menu itemWithTitle:title].keyEquivalentModifierMask=0;
        }
        NSMenuItem *show=[menu itemWithTitle:zh?@"显示全部":@"Show All"];
        show.target=nil;
        show.action=@selector(unhideAllApplications:);
        show.keyEquivalentModifierMask=0;
        item.keyEquivalent=@"q";
        item.keyEquivalentModifierMask=NSEventModifierFlagOption|NSEventModifierFlagCommand;
        item.alternate=YES;
#ifdef WB_FIXTURES
        if(testing && getenv("WB_MENU_AUDIT")){
            BOOL valid=item.alternate && item.action && [item.keyEquivalent isEqual:@"q"] &&
                item.keyEquivalentModifierMask==(NSEventModifierFlagOption|NSEventModifierFlagCommand) &&
                show.action==@selector(unhideAllApplications:);
            fprintf(stderr,"Menu binding %s action=%d\n",command,valid);
        }
#endif
        return;
    }
#ifdef WB_FIXTURES
    if(testing && getenv("WB_MENU_AUDIT"))
        fprintf(stderr,"Menu binding %s action=%d\n",command,item.action!=NULL);
#endif
    // BASIC leaves the system fullscreen key intact even if the terminal
    // binds a second shortcut. GPUI only recognizes "Window" in English.
    if(!strcmp(command,"toggle_fullscreen")){
        // AppKit recognizes the responder selectors from BASIC's MainMenu.xib
        // when positioning tiling commands and adding the Option alternatives.
        NSMenu *menu=item.menu;
        BOOL zh=[item.title isEqual:@"切换全屏"];
        NSMenuItem *min=[menu itemWithTitle:zh?@"最小化":@"Minimize"];
        NSMenuItem *zoom=[menu itemWithTitle:zh?@"缩放":@"Zoom"];
        NSMenuItem *front=[menu itemWithTitle:zh?@"将所有窗口移到前面":@"Bring All to Front"];
        min.target=nil;
        min.action=@selector(performMiniaturize:);
        zoom.target=nil;
        zoom.action=@selector(performZoom:);
        zoom.keyEquivalentModifierMask=0;
        front.target=nil;
        front.action=@selector(arrangeInFront:);
        front.keyEquivalentModifierMask=0;
        if(NSApp.windowsMenu!=item.menu)NSApp.windowsMenu=item.menu;
        for(NSMenuItem *entry in menu.itemArray){
            if(entry.submenu || [entry.title isEqual:zh?@"设为默认":@"Use as Default"])
                entry.keyEquivalentModifierMask=0;
        }
        for(NSMenuItem *entry in [NSApp.mainMenu itemAtIndex:2].submenu.itemArray)
            if(entry.submenu && [entry.title isEqual:zh?@"查找":@"Find"])entry.keyEquivalentModifierMask=0;
        [wbMenuItem(1,NULL,zh?"打开项目工作区…":"Open Project Workspace…") setKeyEquivalentModifierMask:0];
        wbInstallWindowCommands(item);
        wbFullscreenShortcut(item);
#ifdef WB_FIXTURES
        wbFullMenu=item;
#endif
        return;
    }
    if(!strcmp(command,"help")){
        if(NSApp.helpMenu!=item.menu)NSApp.helpMenu=item.menu;
        item.keyEquivalent=@"?";
        item.keyEquivalentModifierMask=NSEventModifierFlagCommand;
#ifdef WB_FIXTURES
        wbHelpMenu=item;
#endif
        return;
    }
    if(!strcmp(command,"toggle_readonly")){
        wbValidateTerminalItem(item,WBMenuReadOnly);
        if(!item.keyEquivalent.length)item.keyEquivalentModifierMask=0;
#ifdef WB_FIXTURES
        wbReadOnlyMenu=item;
#endif
        return;
    }
    if(!strcmp(command,"prompt_surface_title"))wbValidateTerminalItem(item,WBMenuSurfaceTitle);
    if(!strcmp(command,"paste_from_selection")){
        wbValidateTerminalItem(item,WBMenuPasteSelection);
#ifdef WB_FIXTURES
        wbPasteMenu=item;
#endif
    }
    if(!strcmp(command,"undo") || !strcmp(command,"redo"))wbValidateHistory(item,!strcmp(command,"redo"));
    if(!wbMenuBindings)wbMenuBindings=[NSMapTable weakToStrongObjectsMapTable];
    NSString *action=[NSString stringWithUTF8String:command];
    [wbMenuBindings setObject:action forKey:item];
    wbSetEquivalent(item,action,wbBaseConfig);
}
static void wbSyncMenu(ghostty_config_t cfg){
    wbShortcutsChanged=true;
    for(NSMenuItem *item in wbMenuBindings.keyEnumerator.allObjects)
        wbSetEquivalent(item,[wbMenuBindings objectForKey:item],cfg);
}
#ifdef WB_FIXTURES
int wb_fixture_source_history(void *ptr,int invoke, bool keyboard){
    WBSourceView *editor=wb_source(ptr);
    NSWindow *window=editor.window;
    if(!testing || !window.keyWindow || window.firstResponder!=editor)return -1;
    int found=0,enabled=0;
    NSMenuItem *selected=nil;
    for(NSMenuItem *item in wbMenuBindings.keyEnumerator.allObjects){
        WBWindowUndoRule *rule=(WBWindowUndoRule *)item.target;
        if(![rule isKindOfClass:WBWindowUndoRule.class])continue;
        int bit=rule.redo?2:1;
        found|=bit;
        if([rule validateMenuItem:item]){
            enabled|=bit;
            if(bit==invoke)selected=item;
        }
    }
    if(found!=3 || (invoke && !selected))return -1;
    if(selected)dispatch_async(dispatch_get_main_queue(),^{
        if(window.keyWindow && window.firstResponder==editor){
            BOOL sent=NO;
            if(keyboard){
                BOOL redo=invoke==2;
                for(NSNumber *type in @[@(NSEventTypeKeyDown),@(NSEventTypeKeyUp)]){
                    if(!window.keyWindow || window.firstResponder!=editor)return;
                    NSEvent *key=[NSEvent keyEventWithType:type.unsignedIntegerValue location:NSZeroPoint
                        modifierFlags:NSEventModifierFlagCommand|(redo?NSEventModifierFlagShift:0)
                        timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil
                        characters:redo?@"Z":@"z" charactersIgnoringModifiers:redo?@"Z":@"z"
                        isARepeat:NO keyCode:kVK_ANSI_Z];
                    [NSApp sendEvent:key];
                }
                sent=YES;
            }else sent=[NSApp sendAction:selected.action to:selected.target from:selected];
            fprintf(stderr,"Source history keyboard=%d sent=%d length=%lu undo=%d redo=%d key=%s\n",
                keyboard,sent,(unsigned long)editor.string.length,editor.undoManager.canUndo,
                editor.undoManager.canRedo,selected.keyEquivalent.UTF8String);
        }
    });
    return enabled;
}
bool wb_test_history(void *ptr,const char *operation,bool redo,bool keyboard){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSWindow *w=v.window;
    if(!testing||!getenv("WB_WINDOW_UNDO_TEST")||!v.surface)return false;
    if(w.firstResponder!=v||!w.keyWindow){
        fprintf(stderr,"Window undo requires focus active=%d key=%d responder=%d visible=%d\n",NSApp.active,w.keyWindow,w.firstResponder==v,w.visible);
        return false;
    }
    for(NSMenuItem *item in wbMenuBindings.keyEnumerator.allObjects){
        WBWindowUndoRule *rule=(WBWindowUndoRule *)item.target;
        if(![rule isKindOfClass:WBWindowUndoRule.class]||rule.redo!=redo)continue;
        BOOL enabled=[rule validateMenuItem:item];
        // Check the complete title for the active locale, independently
        // of the production formatter (including spacing and verb).
        NSString *expected;
        if(wb_english()){
            expected=[NSString stringWithFormat:@"%@ %s",redo?@"Redo":@"Undo",operation];
        }else if(!strcmp(operation,"New Window")){
            expected=redo?@"重做新建窗口":@"撤销新建窗口";
        }else if(!strcmp(operation,"New Tab")){
            expected=redo?@"重做新建标签页":@"撤销新建标签页";
        }else if(!strcmp(operation,"Close Tab")){
            expected=redo?@"重做关闭标签页":@"撤销关闭标签页";
        }else return false;
        BOOL matches=enabled && [item.title isEqual:expected];
        fprintf(stderr,"Window undo menu=%s enabled=%d matched=%d keyboard=%d\n",item.title.UTF8String,enabled,matches,keyboard);
        if(!matches)return false;
        if(keyboard){
            NSEvent *key=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:NSEventModifierFlagCommand|(redo?NSEventModifierFlagShift:0)
                timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:w.windowNumber context:nil
                characters:redo?@"Z":@"z" charactersIgnoringModifiers:redo?@"Z":@"z"
                isARepeat:NO keyCode:kVK_ANSI_Z];
            return [v performKeyEquivalent:key];
        }
        // Leave the current GPUI update before dispatching the menu item.
        dispatch_async(dispatch_get_main_queue(),^{
            if(w.keyWindow && w.firstResponder==v)[NSApp sendAction:item.action to:item.target from:item];
        });
        return true;
    }
    return false;
}
bool wb_test_terminal_menu(void *ptr,int step){
    WBTerminal *terminal=(__bridge WBTerminal *)ptr;
    if(step==1)return testing && (getenv("WB_STYLE_TEST")||getenv("WB_WINDOW_UNDO_TEST")||getenv("WB_FULLSCREEN_TEST")) &&
        terminal.surface && terminal.window.keyWindow && terminal.window.firstResponder==terminal;
    NSMenuItem *lock=wbReadOnlyMenu,*paste=wbPasteMenu,*full=wbFullMenu,*help=wbHelpMenu;
    if(!testing || !getenv("WB_STYLE_TEST") || step<2 || step>4 || !terminal.surface ||
       !terminal.window.keyWindow || terminal.window.firstResponder!=terminal ||
       ![lock.target isKindOfClass:WBTerminalMenuRule.class] || ![paste.target isKindOfClass:WBTerminalMenuRule.class]){
        fprintf(stderr,"Window menu waiting step=%d surface=%d key=%d responder=%s lock=%s paste=%s\n",
            step,terminal.surface!=NULL,terminal.window.keyWindow,terminal.window.firstResponder.className.UTF8String?:"none",
            [lock.target className].UTF8String?:"none",[paste.target className].UTF8String?:"none");
        return false;
    }
    BOOL bind=full.menu==NSApp.windowsMenu && help.menu==NSApp.helpMenu &&
        [full.keyEquivalent isEqual:@"f"] && full.keyEquivalentModifierMask==NSEventModifierFlagFunction &&
        [help.keyEquivalent isEqual:@"?"] && help.keyEquivalentModifierMask==NSEventModifierFlagCommand;
    BOOL check=terminal.locked==(step==3) && [lock.target validateMenuItem:lock] &&
        lock.state==(terminal.locked?NSControlStateValueOn:NSControlStateValueOff);
    // The fixture uses a private board. No paste is dispatched.
    NSPasteboard *selectionBoard=wbSelectionBoard();
    NSString *saved=[selectionBoard stringForType:NSPasteboardTypeString];
    [selectionBoard clearContents];
    BOOL selection=![paste.target validateMenuItem:paste];
    [selectionBoard setString:@"选区" forType:NSPasteboardTypeString];
    selection=selection && [paste.target validateMenuItem:paste]==!terminal.locked;
    [selectionBoard clearContents];
    if(saved)[selectionBoard setString:saved forType:NSPasteboardTypeString];
    NSMenuItem *copy=[[NSMenuItem alloc] initWithTitle:@"Copy" action:@selector(copy:) keyEquivalent:@""];
    BOOL blank=![terminal validateMenuItem:copy];
    fprintf(stderr,"Window menu step=%d fixed=%d checked=%d selection=%d copyEmpty=%d\n",step,bind,check,selection,blank);
    if(!bind || !check || !selection || !blank)return false;
    // Avoid entering GPUI recursively while the fixture holds the window.
    if(step<4)dispatch_async(dispatch_get_main_queue(),^{
        if(terminal.window.firstResponder==terminal && terminal.window.keyWindow)
            [NSApp sendAction:lock.action to:lock.target from:lock];
    });
    return true;
}
bool wb_check_equivalent(const char *title,bool custom){
    NSMenuItem *item=wbMenuItem(1,NULL,title);
    NSEventModifierFlags flags=NSEventModifierFlagCommand|(custom?NSEventModifierFlagShift:0);
    if(testing)fprintf(stderr,"Menu key=%s mods=%lu\n",item.keyEquivalent.UTF8String,(unsigned long)item.keyEquivalentModifierMask);
    return testing && [item.keyEquivalent isEqual:(custom?@"y":@"n")] && item.keyEquivalentModifierMask==flags;
}
#endif
#ifdef WB_FIXTURES
// Check the live menu target, then exercise AppKit's text import with a
// private pasteboard. Do not read or change the user's general pasteboard.
bool wb_fixture_source_import(void *ptr){
    WBSourceView *text=wb_source(ptr);
    if(!testing || !text.window.keyWindow || text.window.firstResponder!=text ||
       !text.editable || text.hasMarkedText)return false;
    NSMenuItem *paste=nil;
    for(NSMenuItem *item in wbMenuBindings.keyEnumerator.allObjects){
        if([[wbMenuBindings objectForKey:item] isEqual:@"paste_from_clipboard"]){paste=item;break;}
    }
    if(!paste || paste.action!=@selector(paste:))return false;
    id target=[NSApp targetForAction:paste.action to:paste.target from:paste];
    BOOL shortcut=[paste.keyEquivalent isEqual:@"v"] &&
        paste.keyEquivalentModifierMask==NSEventModifierFlagCommand;
    fprintf(stderr,"Source paste target=%d shortcut=%d key=%s flags=%lu\n",
        target==text,shortcut,paste.keyEquivalent.UTF8String,(unsigned long)paste.keyEquivalentModifierMask);
    if(target!=text)return false;
    NSPasteboard *pb=[NSPasteboard pasteboardWithUniqueName];
    [text setSelectedRange:NSMakeRange(0,text.string.length)];
    NSEvent *(^key)(NSEventModifierFlags)=^NSEvent *(NSEventModifierFlags extra){
        return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:NSEventModifierFlagCommand|extra timestamp:0 windowNumber:text.window.windowNumber
            context:nil characters:@"v" charactersIgnoringModifiers:@"v" isARepeat:NO keyCode:kVK_ANSI_V];
    };
    NSString *before=text.string.copy;
    BOOL ok=[pb setString:@"粘贴👩‍💻e\u0301" forType:NSPasteboardTypeString]
        && !wbSourceShortcut(key(NSEventModifierFlagShift),text.window,pb)
        && !wbSourceShortcut(key(NSEventModifierFlagOption),text.window,pb)
        && [before isEqual:text.string] && wbSourceShortcut(key(0),text.window,pb);
    [pb releaseGlobally];
    return ok;
}
int wb_fixture_find_menu(void *ptr){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!testing || !w)return -1;
    // Ghostty intentionally omits performable triggers from its reverse
    // mapping. In that case the workspace dispatches Command-F itself.
    NSMenuItem *find=nil;
    for(NSMenuItem *item in wbMenuBindings.keyEnumerator.allObjects){
        if([[wbMenuBindings objectForKey:item] isEqual:@"start_search"]){find=item;break;}
    }
    if(!find)return -1;
    if(!find.keyEquivalent.length || !w.keyWindow)return 0;
    dispatch_async(dispatch_get_main_queue(),^{
        NSEvent *e=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:NSEventModifierFlagCommand
            timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:w.windowNumber context:nil characters:@"f"
            charactersIgnoringModifiers:@"f" isARepeat:NO keyCode:kVK_ANSI_F];
        BOOL handled=[NSApp.mainMenu performKeyEquivalent:e];
        fprintf(stderr,"Find cmd-f menu=%d key=%d\n",handled,w.keyWindow);
    });
    return true;
}
#endif
