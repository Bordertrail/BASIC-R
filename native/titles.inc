// Non-blocking native sheet. Copy the result to the same terminal object
// that requested it. A closed view cannot rename its replacement.
bool wb_title_sheet(void *ptr,bool tab,const char *initial,const char *title,const char *help,const char *ok,const char *cancel){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSWindow *window=v.window;
    if(!window||window.attachedSheet||!v.surface||v.titleResponse)return false;
    NSString *name=[NSString stringWithUTF8String:initial],*prompt=[NSString stringWithUTF8String:title];
    NSString *detail=[NSString stringWithUTF8String:help],*yes=[NSString stringWithUTF8String:ok],*no=[NSString stringWithUTF8String:cancel];
    __weak WBTerminal *weak=v;
    dispatch_async(dispatch_get_main_queue(),^{
        WBTerminal *target=weak;
        if(!target.surface || target.window!=window || !window.visible || window.attachedSheet || target.titleResponse)return;
        NSAlert *alert=[NSAlert new];
        alert.alertStyle=NSAlertStyleInformational;
        alert.messageText=prompt;
        alert.informativeText=detail;
        NSTextField *field=[[NSTextField alloc] initWithFrame:NSMakeRect(0,0,250,24)];
        field.stringValue=name;
        alert.accessoryView=field;
        [alert addButtonWithTitle:yes];
        [alert addButtonWithTitle:no];
        alert.window.initialFirstResponder=field;
        [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response){
            WBTerminal *owner=weak;
            if(owner.surface && owner.window==window && response==NSAlertFirstButtonReturn){
                owner.titleResponse=field.stringValue;
                owner.responseTab=tab;
            }
        }];
    });
    return true;
}
int wb_title_event(void *ptr,void *out,HistoryReceive receive){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    int event;
    NSString *value;
    if(v.titleResponse){event=v.responseTab?4:3;value=v.titleResponse;v.titleResponse=nil;}
    else if(v.pendingName){event=1;value=v.pendingName;v.pendingName=nil;}
    else if(v.pendingTab){event=2;value=v.pendingTab;v.pendingTab=nil;}
    else return 0;
    NSData *data=[value dataUsingEncoding:NSUTF8StringEncoding];
    receive(out,data.bytes,data.length);
    return event;
}
bool wb_fixture_title(void *ptr,bool ok,const char *value){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing||!v.window.attachedSheet)return false;
    NSWindow *sheet=v.window.attachedSheet;
    if(sheet.preventsApplicationTerminationWhenModal)return false;
    if(![sheet.initialFirstResponder isKindOfClass:NSTextField.class])return false;
    NSString *text=[NSString stringWithUTF8String:value];
    dispatch_async(dispatch_get_main_queue(),^{
        if(v.window.attachedSheet!=sheet)return;
        [(NSTextField *)sheet.initialFirstResponder setStringValue:text];
        [v.window endSheet:sheet returnCode:ok?NSAlertFirstButtonReturn:NSAlertSecondButtonReturn];
    });
    return true;
}

NSInteger wb_tab_parent(void *ptr){
    NSWindow *w=[(__bridge NSView *)ptr window];
    return w.windowNumber;
}
// AppKit can reject a tab during a fullscreen transition. Keep the live
// terminal as a separate window if the destination has become unsuitable.
static BOOL wbAttachTab(NSWindow *parent,NSWindow *child,NSUInteger index,BOOL afterParent){
    if(!parent.contentView || !child.contentView || parent==child || parent.attachedSheet ||
       child.attachedSheet || wbFullState(parent) || wbFullState(child))return NO;
    @try {
        if([parent.tabbedWindows containsObject:child])[parent.tabGroup removeWindow:child];
        NSArray<NSWindow *> *tabs=parent.tabGroup.windows;
        NSWindow *anchor=afterParent?parent:(index<tabs.count?tabs[index]:(tabs.lastObject ?: parent));
        NSWindowOrderingMode order=!afterParent && (index<tabs.count || (!tabs.count && !index))?NSWindowBelow:NSWindowAbove;
        parent.tabbingIdentifier=@"dev.rustworkbench.app.terminal";
        child.tabbingIdentifier=parent.tabbingIdentifier;
        parent.tabbingMode=NSWindowTabbingModePreferred;
        child.tabbingMode=NSWindowTabbingModePreferred;
        [anchor addTabbedWindow:child ordered:order];
        return [parent.tabGroup.windows containsObject:child];
    } @catch(NSException *error) {
        NSLog(@"BASIC-R could not attach terminal tab: %@",error.name);
        return NO;
    }
}
bool wb_append_tab(void){
    return [wbQuickString("window-new-tab-position") isEqual:@"end"];
}
void wb_join_tab(void *ptr,NSInteger number){
    NSWindow *w=[(__bridge NSView *)ptr window];
    NSWindow *parent=[NSApp windowWithWindowNumber:number];
    if(!parent||!w||parent==w||parent.attachedSheet){
        if(testing)fprintf(stderr,"Join unavailable parent=%d child=%d same=%d sheet=%d\n",parent!=nil,w!=nil,w==parent,parent.attachedSheet!=nil);
        return;
    }
    if(parent.miniaturized)[parent deminiaturize:nil];
    dispatch_async(dispatch_get_main_queue(),^{
        if(!w.visible||!parent.visible||parent.attachedSheet){
            if(testing)fprintf(stderr,"Join hidden parent=%d child=%d sheet=%d\n",parent.visible,w.visible,parent.attachedSheet!=nil);
            return;
        }
        BOOL end=wb_append_tab();
        if(!wbAttachTab(parent,w,NSNotFound,!end))return;
        if([parent.tabGroup.windows containsObject:w])parent.tabGroup.selectedWindow=w;
#ifdef WB_FIXTURES
        if(testing)fprintf(stderr,"Ordinary position=%s parent=%zu inserted=%zu count=%zu\n",end?"end":"current",
            [parent.tabbedWindows indexOfObject:parent]+1,[parent.tabbedWindows indexOfObject:w]+1,parent.tabbedWindows.count);
#endif
        [w makeKeyAndOrderFront:nil];
        if(w.tabbedWindows.count>1&&!w.tabGroup.tabBarVisible)[w toggleTabBar:nil];
        if(testing)fprintf(stderr,"Ordinary group=%lu visible=%d\n",w.tabbedWindows.count,w.tabGroup.tabBarVisible);
    });
}
// Undo reinserts a retained surface at its previous position. The anchor
// can be a background tab and new-tab placement preferences don't apply.
void wb_rejoin_tab(void *ptr,NSInteger number,size_t index){
    NSWindow *w=[(__bridge NSView *)ptr window];
    NSWindow *parent=[NSApp windowWithWindowNumber:number];
    if(!parent||!w||parent==w)return;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!wbAttachTab(parent,w,index,NO))return;
        if(w.tabbedWindows.count>1&&!w.tabGroup.tabBarVisible)[w toggleTabBar:nil];
    });
}
void wb_select_tab(void *ptr,size_t index){
    NSWindow *w=[(__bridge NSView *)ptr window];
    NSArray *tabs=w.tabbedWindows;
    if(index>=tabs.count)return;
    NSWindow *next=tabs[index];
    dispatch_async(dispatch_get_main_queue(),^{
        if([w.tabbedWindows containsObject:next])[next makeKeyAndOrderFront:nil];
    });
}
NSInteger wb_tab_index(void *ptr){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w)return -1;
    NSArray *tabs=w.tabbedWindows;
    if(tabs.count<2)return 0;
    return 1+[tabs indexOfObjectIdenticalTo:w];
}
// GPUI 0.3 hides and zeroes the AppKit titlebar accessory because its
// default system-tab example draws a custom bar. Ordinary terminal windows
// use AppKit's bar, including its drag, rename and close targets.
bool wb_restore_tabs(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(window.tabbedWindows.count<2)return false;
    for(NSTitlebarAccessoryViewController *bar in window.titlebarAccessoryViewControllers){
        if(bar.layoutAttribute!=NSLayoutAttributeBottom)continue;
        NSView *v=bar.view;
        if(!v.hidden && NSHeight(v.frame)>1)return true;
        // Changing the accessory height synchronously delivers windowDidResize.
        dispatch_async(dispatch_get_main_queue(),^{
            if(window.tabbedWindows.count<2||![window.titlebarAccessoryViewControllers containsObject:bar])return;
            NSRect frame=v.frame;
            frame.size.height=MAX(28,v.fittingSize.height);
            v.frame=frame;
            v.hidden=NO;
            [v.superview setNeedsLayout:YES];
        });
    }
    return false;
}

#import <objc/runtime.h>
// Track the menu outside GPUI's entity borrow. AppKit's menu tracking runs
// a nested event loop, during which the window may disappear.
@interface WBPageMenu : NSObject
#ifdef WB_FIXTURES
@property(nonatomic,strong) NSMenu *fixture;
#endif
@property(nonatomic) NSInteger result;
@end
@implementation WBPageMenu
- (void)choose:(NSMenuItem *)item { self.result=item.tag; }
@end
static char pageMenuKey;
void wb_page_menu(void *ptr,const char *one,const char *others,const char *right,bool multiple,bool trailing){
    NSView *host=(__bridge NSView *)ptr;
    NSWindow *window=host.window;
    if(!window)return;
    WBPageMenu *state=[WBPageMenu new];
    objc_setAssociatedObject(window,&pageMenuKey,state,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    NSMenu *menu=[NSMenu new];
    menu.autoenablesItems=NO;
    const char *labels[]={one,others,right};
    for(int i=0;i<3;i++){
        NSMenuItem *item=[menu addItemWithTitle:[NSString stringWithUTF8String:labels[i]] action:@selector(choose:) keyEquivalent:@""];
        item.target=state;
        item.tag=i+1;
        item.enabled=i==0||(i==1?multiple:trailing);
    }
    NSPoint location=NSEvent.mouseLocation;
    dispatch_async(dispatch_get_main_queue(),^{
        if(window.visible&&objc_getAssociatedObject(window,&pageMenuKey)==state)
            [menu popUpMenuPositioningItem:nil atLocation:location inView:nil];
        if(!state.result)state.result=-1;
    });
}
void wb_center_launcher(void *ptr){
    __weak NSWindow *window=[(__bridge NSView *)ptr window];
    // A synchronous windowDidMove: would reenter GPUI during a frame.
    dispatch_async(dispatch_get_main_queue(),^{
        if(window.visible)[window center];
    });
}
static char launcherMenuKey;
bool wb_launcher_menu(void *ptr,const char *const *labels,size_t count,NSInteger selected,const float *bounds) {
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!window || !count || window.attachedSheet)return false;
    WBPageMenu *state=[WBPageMenu new];
    NSMenu *menu=[NSMenu new];
    menu.autoenablesItems=NO;
    NSMenuItem *current=nil;
    for(size_t i=0;i<count;i++){
        NSMenuItem *item=[menu addItemWithTitle:[NSString stringWithUTF8String:labels[i]] action:@selector(choose:) keyEquivalent:@""];
        item.target=state;
        item.tag=(NSInteger)i+1;
        if((NSInteger)i==selected){
            current=item;
            item.state=NSControlStateValueOn;
        }
    }
    objc_setAssociatedObject(window,&launcherMenuKey,state,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
#ifdef WB_FIXTURES
    if(testing){state.fixture=menu;return true;}
#endif
    NSPoint location=NSEvent.mouseLocation;
    if(bounds){
        NSView *host=(__bridge NSView *)ptr;
        // Align the checked row's title with the picker, including AX-triggered opens.
        CGFloat y=bounds[1]+bounds[3]*0.5-11;
        NSPoint corner=NSMakePoint(bounds[0]-16,host.flipped?y:NSHeight(host.bounds)-y);
        location=[window convertPointToScreen:[host convertPoint:corner toView:nil]];
        menu.minimumWidth=bounds[2]+8;
    }
    dispatch_async(dispatch_get_main_queue(),^{
        if(window.visible && !window.attachedSheet && objc_getAssociatedObject(window,&launcherMenuKey)==state)
            [menu popUpMenuPositioningItem:current atLocation:location inView:nil];
        if(!state.result)state.result=-1;
    });
    return true;
}
#ifdef WB_FIXTURES
bool wb_fixture_project_controls(void *ptr,double *out){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!testing || !window.contentView)return false;
    WBProjectControls *group=objc_getAssociatedObject(window.contentView,&wbProjectControlsKey);
    if(group.subviews.count!=3)return false;
    for(int i=0;i<3;i++){
        NSButton *button=(NSButton *)group.subviews[i];
        if(!button || button.hiddenOrHasHiddenAncestor || !button.enabled)return false;
        NSRect rect=[button convertRect:button.bounds toView:nil];
        out[i*2]=NSMidX(rect);
        out[i*2+1]=NSHeight(window.frame)-NSMidY(rect);
    }
    return true;
}
void wb_fixture_activate_accessibility(void *ptr){
    if(!testing || (!getenv("WB_LOG_TEST") && !getenv("WB_STRIP_TEST")) || !getenv("WB_AX_CHECK"))return;
    __weak NSView *host=(__bridge NSView *)ptr;
    dispatch_async(dispatch_get_main_queue(),^{
        (void)host.accessibilityChildren;
        (void)host.window.accessibilityChildren;
    });
}
bool wb_fixture_launcher(void *ptr,NSInteger index,NSInteger checked){
    NSWindow *window=[(__bridge NSView *)ptr window];
    WBPageMenu *state=objc_getAssociatedObject(window,&launcherMenuKey);
    if(!testing || !state.fixture || index>=state.fixture.numberOfItems)return false;
    if(getenv("WB_AX_CHECK")){
        __weak NSView *host=(__bridge NSView *)ptr;
        dispatch_async(dispatch_get_main_queue(),^{
            if(host.window==window){
                (void)host.accessibilityChildren;
                (void)window.accessibilityChildren;
            }
        });
    }
    for(NSMenuItem *item in state.fixture.itemArray)
        if((item.state==NSControlStateValueOn)!=(item.tag-1==checked))return false;
    if(index<0)state.result=-1;
    else [state.fixture performActionForItemAtIndex:index];
    return state.result!=0;
}
#endif
NSInteger wb_launcher_choice(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    WBPageMenu *state=objc_getAssociatedObject(window,&launcherMenuKey);
    NSInteger result=state.result;
    if(result)objc_setAssociatedObject(window,&launcherMenuKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return result;
}
NSInteger wb_menu_choice(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    WBPageMenu *state=objc_getAssociatedObject(window,&pageMenuKey);
    NSInteger result=state.result;
    if(result)objc_setAssociatedObject(window,&pageMenuKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return result;
}
void wb_end_session(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    [v shutdown];
}

static bool wbTestFloat;
static NSString *const wbFloatKey=@"TerminalDefaultLevel";
bool wb_window_floating(void *ptr){
    NSWindow *window=ptr?[(__bridge NSView *)ptr window]:NSApp.keyWindow;
    return window && window.level==NSFloatingWindowLevel;
}
void wb_float_window(void *ptr,bool floating){
    NSWindow *window=[(__bridge NSView *)ptr window];
    window.level=floating?NSFloatingWindowLevel:NSNormalWindowLevel;
}
bool wb_float_default(void){
    if(testing)return wbTestFloat;
    return [[NSBundle.mainBundle bundleIdentifier] isEqual:@"dev.rustworkbench.app"] &&
        [NSUserDefaults.standardUserDefaults boolForKey:wbFloatKey];
}
void wb_set_float_default(bool value){
    if(testing){wbTestFloat=value;return;}
    if(![[NSBundle.mainBundle bundleIdentifier] isEqual:@"dev.rustworkbench.app"])return;
    if(value)[NSUserDefaults.standardUserDefaults setBool:YES forKey:wbFloatKey];
    else [NSUserDefaults.standardUserDefaults removeObjectForKey:wbFloatKey];
}
void wb_show_terminals(void){
    if(NSApp.isActive){
        if(NSApp.keyWindow && !(NSApp.keyWindow.styleMask&NSWindowStyleMaskFullScreen))[NSApp hide:nil];
    }else{
        wbRevealHidden();
    }
}
void wb_front(void){
    if(!NSApp.isActive)[NSApp activateIgnoringOtherApps:YES];
    [NSApp arrangeInFront:nil];
}
void wb_poll_resize(void *pane,bool single){
    WBTerminal *v=(__bridge WBTerminal *)pane;
    NSSize request=v.pendingResize;
    if(NSEqualSizes(request,NSZeroSize))return;
    v.pendingResize=NSZeroSize;
    if(!single)return;
    NSWindow *window=v.window;
    dispatch_async(dispatch_get_main_queue(),^{
        NSScreen *screen=window.screen ?: NSScreen.mainScreen;
        if(!v.surface || v.window!=window || !window.visible || !screen || window==wbQuick || window.attachedSheet ||
           window.tabGroup.windows.count>1 || window.styleMask&NSWindowStyleMaskFullScreen ||
           v.inspectorView || v.inspectorRequest>0 || NSIsEmptyRect(v.frame))return;
        NSRect frame=window.frame,visible=screen.visibleFrame;
        CGFloat top=NSMaxY(frame);
#ifdef WB_FIXTURES
        NSRect before=frame;
#endif
        if(request.width>0)frame.size.width=MIN(NSWidth(visible),MAX(window.minSize.width,NSWidth(frame)+request.width-NSWidth(v.frame)));
        if(request.height>0)frame.size.height=MIN(NSHeight(visible),MAX(window.minSize.height,NSHeight(frame)+request.height-NSHeight(v.frame)));
        frame.origin.y=top-NSHeight(frame);
        frame=[window constrainFrameRect:frame toScreen:screen];
        if(!NSEqualRects(window.frame,frame))[window setFrame:frame display:YES];
#ifdef WB_FIXTURES
        if(testing && request.width>0 && request.height==0)
            fprintf(stderr,"VT resize width_changed=%d height_preserved=%d anchor=%d\n",
                NSWidth(window.frame)!=NSWidth(before) && NSWidth(window.frame)==NSWidth(frame),
                NSHeight(window.frame)==NSHeight(before),NSMaxY(window.frame)==top);
#endif
    });
}
static bool wbDefaultFrame(NSWindow *window,WBTerminal *terminal,NSRect *target){
    if(!window || window==wbQuick || window.sheetParent || window.attachedSheet ||
       wbFullState(window) || (window.styleMask&NSWindowStyleMaskFullScreen))return false;
    NSScreen *screen=window.screen?:NSScreen.mainScreen;
    if(!screen)return false;
    NSRect visible=screen.visibleFrame;
    NSRect frame=window.frame;
    bool maximize=false;
    if(wbBaseConfig)ghostty_config_get(wbBaseConfig,&maximize,"maximize",strlen("maximize"));
    if(maximize)frame=visible;
    else {
        NSSize size=terminal.initialSize;
        if(size.width<=0 || size.height<=0)return false;
        NSRect content=window.contentView.bounds;
        CGFloat top=NSMaxY(frame);
        frame.size.width=MIN(NSWidth(visible),MAX(window.minSize.width,size.width+NSWidth(frame)-NSWidth(content)));
        frame.size.height=MIN(NSHeight(visible),MAX(window.minSize.height,size.height+NSHeight(frame)-NSHeight(content)));
        frame.origin.y=top-NSHeight(frame);
        frame=[window constrainFrameRect:frame toScreen:screen];
        if(NSEqualSizes(frame.size,window.frame.size))return false;
    }
    *target=frame;
    return !NSEqualRects(window.frame,frame);
}
bool wb_default_size(void *ptr,void *pane,bool apply){
    NSWindow *window=[(__bridge NSView *)ptr window];
    WBTerminal *terminal=(__bridge WBTerminal *)pane;
    NSRect target;
    if(!wbDefaultFrame(window,terminal,&target))return false;
    if(apply)dispatch_async(dispatch_get_main_queue(),^{
        NSRect updated;
        if(window.visible && wbDefaultFrame(window,terminal,&updated))[window setFrame:updated display:YES];
    });
    return true;
}
#ifdef WB_FIXTURES
bool wb_fixture_default_size(void *ptr,void *pane,bool prepare){
    NSWindow *window=[(__bridge NSView *)ptr window];
    WBTerminal *v=(__bridge WBTerminal *)pane;
    if(!testing || !window || !v || window==wbQuick)return false;
    NSRect frame;
    if(prepare){
        if(wbDefaultFrame(window,v,&frame))return false;
        v.initialSize=window.contentView.bounds.size;
        if(wbDefaultFrame(window,v,&frame))return false;
        v.initialSize=NSMakeSize(740,420);
        return wbDefaultFrame(window,v,&frame);
    }
    BOOL ok=NSEqualSizes(window.contentView.bounds.size,NSMakeSize(740,420)) && !wbDefaultFrame(window,v,&frame);
    v.initialSize=NSZeroSize;
    return ok;
}
#endif
bool wb_initial_window(void){
    bool value=true;
    const char *key="initial-window";
    if(wbBaseConfig)ghostty_config_get(wbBaseConfig,&value,key,strlen(key));
    return value;
}
bool wb_quit_after_last(void){
    bool value=false;
    const char *key="quit-after-last-window-closed";
    if(wbBaseConfig)ghostty_config_get(wbBaseConfig,&value,key,strlen(key));
    return value;
}

bool wb_drop_tab(void){return [wbQuickString("macos-dock-drop-behavior") isEqual:@"new-tab"];}
bool wb_document_alert(const char *message,const char *detail,bool execute){
    if(testing)return false;
    NSAlert *alert=[NSAlert new];
    alert.alertStyle=NSAlertStyleWarning;
    alert.messageText=[NSString stringWithUTF8String:message];
    alert.informativeText=[NSString stringWithUTF8String:detail];
    bool en=[NSLocale.preferredLanguages.firstObject hasPrefix:@"en"];
    [alert addButtonWithTitle:execute?(en?@"Allow":@"允许"):(en?@"OK":@"好")];
    if(execute){
        [alert addButtonWithTitle:en?@"Cancel":@"取消"];
        alert.buttons.firstObject.keyEquivalent=@"";
        alert.buttons.lastObject.keyEquivalent=@"\r";
    }
    return [alert runModal]==NSAlertFirstButtonReturn && execute;
}

#ifdef WB_FIXTURES
void wb_fixture_request_quit(void){
    if(testing)dispatch_async(dispatch_get_main_queue(), ^{[NSApp terminate:nil];});
}
#endif

// Called immediately before GPUI posts its terminate block on the same queue.
// Removing a tab resizes siblings synchronously. Do that while all handles exist.
void wb_prepare_termination(void){
    dispatch_async(dispatch_get_main_queue(), ^{
        for(NSWindow *window in NSApp.windows.copy){
            if(![window.tabbingIdentifier isEqual:@"dev.rustworkbench.app.terminal"])continue;
            NSWindowTabGroup *group=window.tabGroup;
            if(group.windows.count>1)[group removeWindow:window];
        }
    });
}

// kind 1 inserts a separator, 2 opens the final submenu, 3 marks a destructive item, 4 is a section heading.
void *wb_context_menu(void *ptr,const char **titles,const uint8_t *flags,size_t count,NSInteger fixture,const float *anchor){
    NSView *host=(__bridge NSView *)ptr;
    NSWindow *window=host.window;
    if(!window||!count)return NULL;
    WBPageMenu *state=[WBPageMenu new];
    NSMenu *root=[NSMenu new], *menu=root;
    menu.autoenablesItems=NO;
    for(size_t i=0;i<count;i++){
        if(flags[i]&32)menu=root; // Return from a submenu before the next item.
        uint8_t kind=flags[i]&7;
        if(kind==1){[menu addItem:NSMenuItem.separatorItem];continue;}
        NSString *title=[NSString stringWithUTF8String:titles[i]];
        if(kind==4){
            if(@available(macOS 14.0,*)){
                [menu addItem:[NSMenuItem sectionHeaderWithTitle:title]];
                continue;
            }
        }
        NSMenuItem *item=[menu addItemWithTitle:title action:@selector(choose:) keyEquivalent:@""];
        item.target=state;
        item.tag=(NSInteger)i+1;
        item.enabled=kind!=4 && (flags[i]&8)==0;
        if(flags[i]&16)item.state=NSControlStateValueOn;
        if(kind==2){
            item.action=NULL;
            item.submenu=[[NSMenu alloc] initWithTitle:title];
            menu=item.submenu;
            menu.autoenablesItems=NO;
        }
        if(kind==3 && item.enabled){
            item.attributedTitle=[[NSAttributedString alloc] initWithString:title attributes:@{NSForegroundColorAttributeName:NSColor.systemRedColor}];
        }
    }
    NSPoint location=NSEvent.mouseLocation;
    NSMenuItem *selected=nil;
    if(anchor){
        // Read the temporary Rust array before dispatching into AppKit tracking.
        CGFloat x=anchor[0], y=anchor[1], width=anchor[2];
        if(width>0){
            root.minimumWidth=width;
            for(NSMenuItem *item in root.itemArray){
                if(item.state==NSControlStateValueOn){selected=item;break;}
            }
        }
        // Borderless menu labels have one point of side padding on each edge.
        if(width==0)root.minimumWidth=ceil(root.size.width)+2;
        if(!host.flipped)y=NSMaxY(host.bounds)-y;
        location=[window convertPointToScreen:[host convertPoint:NSMakePoint(x,y) toView:nil]];
    }
#ifdef WB_FIXTURES
    if(testing && fixture==-1 && anchor && count==4 && getenv("WB_SCREENSHOTS")){
        atomic_store(&wbMenuTracking,true);
        // Start outside a main-dispatch-queue drain. AppKit's nested
        // tracking loop can then service ScreenCaptureKit's callbacks.
        [NSTimer scheduledTimerWithTimeInterval:0.01 repeats:NO block:^(NSTimer *timer){
            wbTrackAppearanceMenu(root,window,location);
            state.result=-1;
            atomic_store(&wbMenuTracking,false);
        }];
        return (__bridge_retained void *)state;
    }
    if(testing && fixture){
        if(anchor){
            NSInteger checked=0;
            for(NSMenuItem *item in root.itemArray)if(item.state==NSControlStateValueOn)checked=item.tag;
            fprintf(stderr,"Style picker count=%ld selected=%ld target=%ld anchor=%.0f,%.0f,%.0f\n",
                (long)root.numberOfItems,(long)checked-1,(long)fixture-1,anchor[0],anchor[1],anchor[2]);
        }
        NSMenuItem *item=[root itemWithTag:fixture];
        if(!item)for(NSMenuItem *parent in root.itemArray){
            item=[parent.submenu itemWithTag:fixture];
            if(item)break;
        }
        if(item.enabled && item.action)[state choose:item];else state.result=-1;
        return (__bridge_retained void *)state;
    }
#endif
    dispatch_async(dispatch_get_main_queue(),^{
        if(window.visible && !window.attachedSheet)[root popUpMenuPositioningItem:selected atLocation:location inView:nil];
        if(!state.result)state.result=-1;
    });
    return (__bridge_retained void *)state;
}
NSInteger wb_context_result(void *ptr){return [(__bridge WBPageMenu *)ptr result];}

#ifdef WB_FIXTURES
NSInteger wb_fixture_menu_tags(void){
    // Only inspect direct commands, never the lazy Services menu.
    NSInteger end=-1;
    for(NSMenuItem *section in NSApp.mainMenu.itemArray)
        for(NSMenuItem *item in section.submenu.itemArray)
            if(item.action==NSSelectorFromString(@"handleGPUIMenuItem:"))
                end=MAX(end,item.tag);
    return end;
}
bool wb_dock_select(NSInteger index){
    if(!testing || index<0 || index>1)return false;
    NSMenu *menu=[NSApp.delegate applicationDockMenu:NSApp];
    if(menu.numberOfItems!=2 || ![menu itemAtIndex:index].action){
        fprintf(stderr,"Dock missing menu index=%ld count=%ld\n",index,menu.numberOfItems);
        return false;
    }
    dispatch_async(dispatch_get_main_queue(),^{
        // AppKit normally updates and validates the menu when opening it.
        // This probe calls performAction directly, without opening the menu.
        [menu update];
        NSMenuItem *item=[menu itemAtIndex:index];
        id receiver=[NSApp targetForAction:item.action to:item.target from:item];
        fprintf(stderr,"Dock index=%ld enabled=%d tag=%ld target=%d active=%d key=%d main=%d\n",
            index,item.enabled,item.tag,receiver==NSApp.delegate,NSApp.active,NSApp.keyWindow!=nil,NSApp.mainWindow!=nil);
        [menu performActionForItemAtIndex:index];
    });
    return true;
}
#endif

// Restrict lookups to app-owned submenus. Do not enumerate Services or
// injected system items, whose contents can be populated lazily.
static NSMenuItem *wbMenuItem(NSInteger index,const char *parent,const char *title){
    if(index<0 || index>=NSApp.mainMenu.numberOfItems)return nil;
    NSMenu *menu=[NSApp.mainMenu itemAtIndex:index].submenu;
    if(parent)menu=[menu itemWithTitle:[NSString stringWithUTF8String:parent]].submenu;
    return [menu itemWithTitle:[NSString stringWithUTF8String:title]];
}
void wb_menu_symbol(NSInteger index,const char *parent,const char *title,const char *symbol){
    if(@available(macOS 26.0,*)){
        NSMenuItem *item=wbMenuItem(index,parent,title);
        item.image=[NSImage imageWithSystemSymbolName:[NSString stringWithUTF8String:symbol] accessibilityDescription:item.title];
    }
#ifdef WB_FIXTURES
    if(testing && getenv("WB_MENU_AUDIT")){
        NSMenuItem *item=wbMenuItem(index,parent,title);
        BOOL expected=NO;
        if(@available(macOS 26.0,*))expected=YES;
        fprintf(stderr,"Menu symbol %s matched=%d imagePolicy=%d\n",symbol,item!=nil,(item.image!=nil)==expected);
    }
#endif
}
#ifdef WB_FIXTURES
bool wb_check_menu(const char *quick,const char *inspector,const char *find,bool visible){
    NSMenuItem *q=wbMenuItem(3,NULL,quick), *i=wbMenuItem(3,NULL,inspector);
    NSMenu *f=wbMenuItem(2,NULL,find).submenu;
    return testing && q && i && q.state==(visible?NSControlStateValueOn:NSControlStateValueOff)
        && i.state==NSControlStateValueOff && f.numberOfItems==8 &&
        [f itemAtIndex:3].separatorItem && [f itemAtIndex:5].separatorItem;
}
#endif


bool wb_config_sheet(void *ptr,NSInteger parentNumber,int operation){
    NSWindow *sheet=[(__bridge NSView *)ptr window];
    NSWindow *parent=[NSApp windowWithWindowNumber:parentNumber];
    if(!sheet || !parent || sheet==parent)return operation==3;
    BOOL attached=sheet.sheetParent==parent || parent.attachedSheet==sheet;
    if(operation==1)return attached;
    if(operation==3)return [objc_getAssociatedObject(sheet,&wbConfigSheetKey) isEqual:@3];
    if(operation==0){
        if(!parent.visible || parent.attachedSheet || sheet.sheetParent)return false;
        objc_setAssociatedObject(sheet,&wbConfigSheetKey,@1,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        dispatch_async(dispatch_get_main_queue(),^{
            if(!parent.visible || parent.attachedSheet || sheet.sheetParent ||
               ![objc_getAssociatedObject(sheet,&wbConfigSheetKey) isEqual:@1]){
                objc_setAssociatedObject(sheet,&wbConfigSheetKey,@3,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
                return;
            }
            sheet.appearance=parent.appearance;
            sheet.preventsApplicationTerminationWhenModal=NO;
            [parent beginSheet:sheet completionHandler:^(NSModalResponse code){
                objc_setAssociatedObject(sheet,&wbConfigSheetKey,@3,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            }];
#ifdef WB_FIXTURES
            if(testing)fprintf(stderr,"Configuration sheet attached=%d parent=%d visible=%d\n",parent.attachedSheet==sheet,sheet.sheetParent==parent,sheet.visible);
#endif
        });
    }else if(operation==2){
        NSView *host=(__bridge NSView *)ptr;
        objc_setAssociatedObject(sheet,&wbConfigSheetKey,@2,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        dispatch_async(dispatch_get_main_queue(),^{
            // Return focus while the child GPUI window can still receive the
            // modifier refresh queued by its native first-responder callback.
            if(host.window==sheet)[sheet makeFirstResponder:host];
            if(sheet.sheetParent==parent || parent.attachedSheet==sheet)[parent endSheet:sheet];
            else objc_setAssociatedObject(sheet,&wbConfigSheetKey,@3,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        });
    }
    return true;
}

bool wb_fetch_time(char *out, size_t capacity){
    if(!NSThread.isMainThread)return false;
    NSString *time=[NSDateFormatter localizedStringFromDate:NSDate.date
        dateStyle:NSDateFormatterNoStyle timeStyle:NSDateFormatterMediumStyle];
    return [time getCString:out maxLength:capacity encoding:NSUTF8StringEncoding];
}

// Like Date.formatted(date: .abbreviated / .omitted, time: .shortened).
bool wb_run_date(uint64_t millis, bool withDate, char *out, size_t capacity){
    if(!NSThread.isMainThread || millis>253402300799999ULL)return false;
    static NSDateFormatter *formats[2];
    static dispatch_once_t once;
    dispatch_once(&once,^{
        for(int i=0;i<2;i++){
            NSDateFormatter *f=[NSDateFormatter new];
            f.locale=NSLocale.autoupdatingCurrentLocale;
            f.timeZone=NSTimeZone.localTimeZone;
            f.dateStyle=i?NSDateFormatterMediumStyle:NSDateFormatterNoStyle;
            f.timeStyle=NSDateFormatterShortStyle;
            formats[i]=f;
        }
    });
    NSDate *date=[NSDate dateWithTimeIntervalSince1970:millis/1000.0];
    return [[formats[withDate] stringFromDate:date] getCString:out maxLength:capacity encoding:NSUTF8StringEncoding];
}

// The response belongs to the old terminal even if the project changes tabs.
static char wbServiceDecision,wbServicePrompt;
int wb_service_replace(void *host,void *terminal,int op){
    NSWindow *window=[(__bridge NSView *)host window];
    WBTerminal *view=(__bridge WBTerminal *)terminal;
    if(!view || !view.surface || !window)return 1;
    NSNumber *decision=objc_getAssociatedObject(view,&wbServiceDecision);
    if(op==0){
        if(!decision)return 1;
        if(decision.intValue)objc_setAssociatedObject(view,&wbServiceDecision,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        return decision.intValue;
    }
#ifdef WB_FIXTURES
    if(testing && (op==2 || op==3)){
        NSWindow *sheet=window.attachedSheet;
        if(!sheet || ![objc_getAssociatedObject(sheet,&wbServicePrompt) isEqual:@YES])return 1;
        dispatch_async(dispatch_get_main_queue(),^{
            if(window.attachedSheet==sheet)
                [window endSheet:sheet returnCode:op==2?NSAlertFirstButtonReturn:NSAlertSecondButtonReturn];
        });
        return 0;
    }
#endif
    if(op!=1 || decision || window.attachedSheet || !window.visible)return 1;
    objc_setAssociatedObject(view,&wbServiceDecision,@0,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    __weak WBTerminal *weak=view;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!weak.surface)return;
        if(!window.visible || window.attachedSheet){
            objc_setAssociatedObject(weak,&wbServiceDecision,@1,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            return;
        }
        NSAlert *alert=[NSAlert new];
        BOOL english=wb_english();
        alert.messageText=english?@"Replace this terminal with the configured service?":@"使用已配置的服务替换此终端？";
        alert.informativeText=english?@"A foreground job may still be running.":@"前台可能还有作业在运行。";
        [alert addButtonWithTitle:english?@"Cancel":@"取消"];
        NSButton *replace=[alert addButtonWithTitle:english?@"Start Service":@"启动服务"];
        replace.hasDestructiveAction=YES;
        objc_setAssociatedObject(alert.window,&wbServicePrompt,@YES,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse code){
            WBTerminal *owner=weak;
            if(owner)objc_setAssociatedObject(owner,&wbServiceDecision,code==NSAlertSecondButtonReturn?@2:@1,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        }];
    });
    return 0;
}

#include "project_dust.inc"

static const NSTimeInterval wbProjectHoldSeconds=2.0;

// A short click, keyboard activation or accessibility press must never dispatch
// the close tag. Only continuous tracking inside this specific button can.
@interface WBProjectHoldButton : NSButton
@property(nonatomic,weak) WBPageMenu *receiver;
@property(nonatomic) BOOL holding;
@property(nonatomic) CGFloat progress;
@property(nonatomic,strong) NSTimer *returnTimer;
@property(nonatomic) BOOL restoredHover;
@end

@implementation WBProjectHoldButton
- (instancetype)initWithFrame:(NSRect)frame {
    if((self=[super initWithFrame:frame])){
        [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingMouseEnteredAndExited|NSTrackingActiveAlways|NSTrackingInVisibleRect
            owner:self userInfo:nil]];
    }
    return self;
}
- (void)mouseExited:(NSEvent *)event {
    [super mouseExited:event];
    if(self.restoredHover){
        self.restoredHover=NO;
        self.superview.needsDisplay=YES;
    }
}
- (void)drawRect:(NSRect)rect {
    if(!self.holding && !self.returnTimer)[super drawRect:rect];
}
- (void)resetDust {
    [self.returnTimer invalidate];
    self.returnTimer=nil;
    self.restoredHover=NO;
    self.holding=NO;
    self.progress=0;
    self.needsDisplay=YES;
    self.superview.needsDisplay=YES;
}
- (void)viewWillMoveToWindow:(NSWindow *)window {
    if(window!=self.window)[self resetDust];
    [super viewWillMoveToWindow:window];
}
- (void)cancelHold {
    if(!self.holding)return;
    self.holding=NO;
    CGFloat from=self.progress;
    if(from<=0 || self.receiver.result || !self.window.visible || !NSApp.active){
        [self resetDust];
        return;
    }
    // Reuse the exact particle paths. Only the visual progress runs backwards.
    // A subsequent press always needs its own full two seconds.
    NSTimeInterval start=NSProcessInfo.processInfo.systemUptime;
    NSTimeInterval duration=.12+.46*from;
    __weak WBProjectHoldButton *weak=self;
    self.returnTimer=[NSTimer timerWithTimeInterval:1.0/60.0 repeats:YES block:^(NSTimer *timer){
        WBProjectHoldButton *button=weak;
        if(button.returnTimer!=timer){[timer invalidate];return;}
        CGFloat t=(NSProcessInfo.processInfo.systemUptime-start)/duration;
        if(t>=1 || !button.window.visible || !NSApp.active || button.receiver.result){
            [button resetDust];
            // AppKit can drop the menu highlight on mouseUp while the
            // pointer still hovers over the custom close button.
            if(t>=1 && button.window.visible && NSApp.active && !button.receiver.result)
                button.restoredHover=NSPointInRect([button convertPoint:button.window.mouseLocationOutsideOfEventStream fromView:nil],button.bounds);
            return;
        }
        button.progress=from*(1-wbDustSmooth(t));
        button.superview.needsDisplay=YES;
    }];
    [NSRunLoop.mainRunLoop addTimer:self.returnTimer forMode:NSEventTrackingRunLoopMode];
    [NSRunLoop.mainRunLoop addTimer:self.returnTimer forMode:NSDefaultRunLoopMode];
}
- (BOOL)advanceHold:(NSTimeInterval)elapsed {
    self.progress=MIN(1,elapsed/wbProjectHoldSeconds);
    self.superview.needsDisplay=YES;
    if(elapsed<wbProjectHoldSeconds)return NO;
    if(!self.receiver.result)self.receiver.result=self.tag;
    [self.enclosingMenuItem.menu cancelTrackingWithoutAnimation];
    return YES;
}
- (void)mouseDown:(NSEvent *)down {
    NSWindow *window=self.window;
    NSMenu *menu=self.enclosingMenuItem.menu;
    if(!menu || !window || down.type!=NSEventTypeLeftMouseDown)return;
    // Use the menu tracking run loop so the deadline fires even when the
    // pointer is stationary. Do not leave a timer behind when the menu ends.
    NSTimeInterval start=down.timestamp;
    NSEventMask mask=NSEventMaskLeftMouseUp|NSEventMaskLeftMouseDragged|NSEventMaskKeyDown;
    NSString *hint=self.toolTip;
    self.toolTip=nil;
    [self resetDust];
    self.holding=YES;
    while(window.visible && self.window==window && NSApp.active && !self.receiver.result){
        @autoreleasepool {
            NSTimeInterval remaining=start+wbProjectHoldSeconds-NSProcessInfo.processInfo.systemUptime;
            NSTimeInterval wait=self.holding?MIN(1.0/60.0,MAX(0,remaining)):1.0/60.0;
            NSEvent *event=[NSApp nextEventMatchingMask:mask
                untilDate:[NSDate dateWithTimeIntervalSinceNow:wait]
                inMode:NSEventTrackingRunLoopMode dequeue:YES];
            if(!window.visible || self.window!=window || !NSApp.active)break;
            if(event && event.type==NSEventTypeKeyDown){
                [menu cancelTracking];
                break;
            }
            NSPoint point=[self convertPoint:window.mouseLocationOutsideOfEventStream fromView:nil];
            BOOL inside=NSPointInRect(point,self.bounds) &&
                (!event || NSPointInRect([self convertPoint:event.locationInWindow fromView:nil],self.bounds));
            if(event && event.type==NSEventTypeLeftMouseUp){
                // A release may arrive between the last display tick and the deadline tick.
                if(self.holding && inside && event.timestamp-start>=wbProjectHoldSeconds)
                    [self advanceHold:event.timestamp-start];
                break;
            }
            if(!(NSEvent.pressedMouseButtons&1))break;
            if(self.holding && !inside){
                [self cancelHold];
            }
            // Consume the rest of a cancelled drag so releasing over a name
            // cannot accidentally switch workspaces.
            if(self.holding && [self advanceHold:NSProcessInfo.processInfo.systemUptime-start])break;
        }
    }
    [self cancelHold];
    self.toolTip=hint;
}
@end

// The row and its trailing button have distinct actions. Returning on a
// highlighted menu item always switches projects, never closes one.
@interface WBProjectRow : NSView
@property(nonatomic,strong) WBProjectHoldButton *closeButton;
@property(nonatomic,strong) WBProjectDust *dust;
@property(nonatomic,weak) WBPageMenu *receiver;
@property(nonatomic,copy) NSString *name;
@property(nonatomic) BOOL current;
@end

@implementation WBProjectRow
- (instancetype)initWithItem:(NSMenuItem *)item closeTag:(NSInteger)tag width:(CGFloat)width {
    self=[super initWithFrame:NSMakeRect(0,0,width,24)];
    if(self){
        _receiver=item.target;
        _name=item.title;
        _current=item.state==NSControlStateValueOn;
        self.autoresizingMask=NSViewWidthSizable;
        self.toolTip=item.toolTip;
        NSImage *image=[NSImage imageWithSystemSymbolName:@"xmark" accessibilityDescription:nil];
        _closeButton=[[WBProjectHoldButton alloc]initWithFrame:NSZeroRect];
        _closeButton.image=image;
        _closeButton.imagePosition=NSImageOnly;
        _closeButton.receiver=_receiver;
        _closeButton.symbolConfiguration=[NSImageSymbolConfiguration configurationWithPointSize:10 weight:NSFontWeightSemibold];
        _closeButton.bezelStyle=NSBezelStyleInline;
        _closeButton.showsBorderOnlyWhileMouseInside=YES;
        _closeButton.tag=tag;
        _closeButton.frame=NSMakeRect(NSWidth(self.bounds)-29,2,20,20);
        _closeButton.autoresizingMask=NSViewMinXMargin;
        _closeButton.toolTip=[NSString stringWithFormat:wb_english()?@"Hold for %g seconds to close %@":@"长按 %g 秒关闭项目“%@”",wbProjectHoldSeconds,_name];
        _closeButton.accessibilityLabel=_closeButton.toolTip;
        [self addSubview:_closeButton];
    }
    return self;
}
- (void)paintRowSelected:(BOOL)selected {
    if(selected){
        [NSColor.selectedContentBackgroundColor setFill];
        [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,5,0) xRadius:5 yRadius:5] fill];
    }
    NSColor *color=selected?NSColor.selectedMenuItemTextColor:NSColor.labelColor;
    NSMutableParagraphStyle *style=[NSMutableParagraphStyle new];
    style.lineBreakMode=NSLineBreakByTruncatingMiddle;
    NSDictionary *attrs=@{NSFontAttributeName:[NSFont menuFontOfSize:0],NSForegroundColorAttributeName:color,NSParagraphStyleAttributeName:style};
    CGFloat h=ceil([@"Ag" sizeWithAttributes:attrs].height);
    CGFloat y=floor((NSHeight(self.bounds)-h)/2);
    if(self.current)[@"✓" drawAtPoint:NSMakePoint(10,y) withAttributes:attrs];
    [self.name drawInRect:NSMakeRect(24,y,NSWidth(self.bounds)-56,h) withAttributes:attrs];
}
- (void)drawRect:(NSRect)rect {
    if(self.closeButton.holding || self.closeButton.returnTimer){
        if(!self.dust){
            self.dust=[[WBProjectDust alloc] initWithSize:self.bounds.size paint:^{
                [self paintRowSelected:YES];
                NSRect button=self.closeButton.frame;
                CGFloat x=NSMidX(button),y=NSMidY(button);
                NSBezierPath *cross=[NSBezierPath bezierPath];
                cross.lineWidth=1.5;
                cross.lineCapStyle=NSLineCapStyleRound;
                for(int sign=-1;sign<=1;sign+=2){
                    [cross moveToPoint:NSMakePoint(x-3.25,y-sign*3.25)];
                    [cross lineToPoint:NSMakePoint(x+3.25,y+sign*3.25)];
                }
                [NSColor.whiteColor setStroke];
                [cross stroke];
            }];
        }
        if(self.dust){
            [self.dust drawProgress:self.closeButton.progress];
            return;
        }
    }
    self.dust=nil;
    BOOL selected=self.enclosingMenuItem.highlighted ||
        (self.closeButton.restoredHover && !self.enclosingMenuItem.menu.highlightedItem);
    self.closeButton.contentTintColor=selected?NSColor.selectedMenuItemTextColor:NSColor.secondaryLabelColor;
    [self paintRowSelected:selected];
}
- (void)mouseUp:(NSEvent *)event {
    NSPoint p=[self convertPoint:event.locationInWindow fromView:nil];
    if(!NSPointInRect(p,self.bounds) || NSPointInRect(p,self.closeButton.frame))return;
    NSMenuItem *item=self.enclosingMenuItem;
    [self.receiver choose:item];
    [item.menu cancelTracking];
}
@end

// NSMenu has no maximum width. Measure standard items with AppKit, including
// the arrow column it reserves for every item when a submenu is present.
static void wbFitProjectMenu(NSMenu *menu,CGFloat width,BOOL en,BOOL hasSubmenu){
    menu.minimumWidth=width;
    NSMenu *measure=[NSMenu new];
    NSMenuItem *sample=[measure addItemWithTitle:@"" action:nil keyEquivalent:@""];
    if(hasSubmenu)sample.submenu=[NSMenu new];
    for(NSMenuItem *item in menu.itemArray){
        if(item.separatorItem)continue;
        NSString *full=item.title;
        sample.title=full;
        if(measure.size.width<=width)continue;
        item.accessibilityLabel=full;
        if(!item.toolTip.length)item.toolTip=full;
        if(item.submenu)sample.title=en?@"Forget Recent":@"移除记录";
        else if(item==menu.itemArray.lastObject)sample.title=en?@"Open…":@"打开工作区…";
        if(measure.size.width<=width){item.title=sample.title;continue;}
        NSString *title=sample.title;
        NSUInteger low=0,high=title.length-1;
        NSString *best=@"…";
        while(low<high){
            NSUInteger keep=(low+high+1)/2;
            NSRange cut=[title rangeOfComposedCharacterSequencesForRange:NSMakeRange(keep/2,title.length-keep)];
            sample.title=[title stringByReplacingCharactersInRange:cut withString:@"…"];
            if(measure.size.width<=width){low=keep;best=sample.title;}
            else high=keep-1;
        }
        item.title=best;
    }
}
static char wbProjectMenuKey;
bool wb_project_menu(void *ptr,const char *const *labels,const char *const *paths,const uint8_t *loaded,size_t count,size_t selected,float x,float y,float width){
    NSView *host=(__bridge NSView *)ptr;
    NSWindow *window=host.window;
    if(!window || window.attachedSheet || selected>=count || !(width>0))return false;
    WBPageMenu *state=[WBPageMenu new];
    BOOL en=wb_english();
    NSMenu *menu=[[NSMenu alloc]initWithTitle:en?@"Project Workspaces":@"项目工作区"];
    NSMenu *parked=[NSMenu new];
    menu.autoenablesItems=NO;
    parked.autoenablesItems=NO;
    for(size_t i=0;i<count;i++){
        NSString *name=[NSString stringWithUTF8String:labels[i]];
        NSString *path=[NSString stringWithUTF8String:paths[i]];
        NSMenuItem *item=[menu addItemWithTitle:name.isAbsolutePath?name.stringByAbbreviatingWithTildeInPath:name action:@selector(choose:) keyEquivalent:@""];
        item.target=state;
        item.tag=i+1;
        item.toolTip=path;
        if(i==selected)item.state=NSControlStateValueOn;
        if(!loaded[i]){
            NSMenuItem *remove=[parked addItemWithTitle:path.stringByAbbreviatingWithTildeInPath action:@selector(choose:) keyEquivalent:@""];
            remove.target=state;
            remove.tag=count+1+i;
        }else{
            item.view=[[WBProjectRow alloc]initWithItem:item closeTag:count*2+2+i width:width];
        }
    }
    if(parked.numberOfItems){
        NSMenuItem *item=[menu addItemWithTitle:en?@"Forget Unopened Workspace":@"移除未打开的工作区记录" action:nil keyEquivalent:@""];
        item.submenu=parked;
    }
    [menu addItem:NSMenuItem.separatorItem];
    NSMenuItem *open=[menu addItemWithTitle:en?@"Open Project Workspace…":@"打开项目工作区…" action:@selector(choose:) keyEquivalent:@""];
    open.target=state;
    open.tag=count*2+1;
    wbFitProjectMenu(menu,width,en,parked.numberOfItems>0);
    objc_setAssociatedObject(window,&wbProjectMenuKey,state,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
#ifdef WB_FIXTURES
    if(testing){
        CGFloat actual=menu.size.width;
        fprintf(stderr,"Project menu x=%.2f tab=%.2f menu=%.2f\n",x,width,actual);
        if(fabs(actual-width)>0.5)return false;
        for(NSMenuItem *item in menu.itemArray)
            if(item.view && fabs(NSWidth(item.view.frame)-width)>0.5)return false;
        state.fixture=menu;
        return true;
    }
#endif
    NSPoint anchor=NSMakePoint(x,host.isFlipped?y:NSHeight(host.bounds)-y);
    dispatch_async(dispatch_get_main_queue(),^{
        if(window.visible && !window.attachedSheet && objc_getAssociatedObject(window,&wbProjectMenuKey)==state)
            [menu popUpMenuPositioningItem:nil atLocation:anchor inView:host];
        if(!state.result)state.result=-1;
    });
    return true;
}
NSInteger wb_project_choice(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    WBPageMenu *state=objc_getAssociatedObject(window,&wbProjectMenuKey);
    NSInteger result=state.result;
    if(result)objc_setAssociatedObject(window,&wbProjectMenuKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return result;
}
#ifdef WB_FIXTURES
bool wb_project_fixture(void *ptr,NSInteger selected,NSInteger parked){
    NSWindow *window=[(__bridge NSView *)ptr window];
    WBPageMenu *state=objc_getAssociatedObject(window,&wbProjectMenuKey);
    NSMenu *menu=state.fixture;
    if(!testing || !menu || menu.numberOfItems!=(parked<0?4:6))return false;
    NSInteger n=parked<0?2:3;
    for(NSInteger i=0;i<n;i++){
        NSMenuItem *item=[menu itemAtIndex:i];
        if(!item.toolTip.length || (item.state==NSControlStateValueOn)!=(i==selected))return false;
        WBProjectRow *row=(WBProjectRow *)item.view;
        if(i==parked){if(row)return false;continue;}
        if(!row || row.closeButton.tag!=2*n+2+i || row.current!=(i==selected) || ![row.name isEqual:item.accessibilityLabel?:item.title])return false;
    }
    if(![menu itemAtIndex:menu.numberOfItems-2].separatorItem || menu.itemArray.lastObject.tag!=n*2+1)return false;
    if(parked==-3 || parked==-4){
        NSInteger target=parked==-3?1-selected:selected;
        WBProjectRow *row=(WBProjectRow *)[menu itemAtIndex:target].view;
        if([row.closeButton advanceHold:1.999] || state.result)return false;
        if(![row.closeButton advanceHold:2.0])return false;
        return state.result==2*n+2+target;
    }
    if(parked==-2){
        NSInteger other=1-selected;
        [menu performActionForItemAtIndex:other];
        return state.result==other+1;
    }
    if(parked<0){state.result=-1;return true;}
    NSMenuItem *duplicate=[menu itemAtIndex:parked];
    NSString *full=duplicate.toolTip.stringByAbbreviatingWithTildeInPath;
    if(![duplicate.title isEqual:full] && ![duplicate.accessibilityLabel isEqual:full])return false;
    NSMenu *sub=[menu itemAtIndex:n].submenu;
    if(sub.numberOfItems!=1 || [sub itemAtIndex:0].tag!=n+1+parked)return false;
    [sub performActionForItemAtIndex:0];
    return state.result==n+1+parked;
}
#endif

#ifdef WB_FIXTURES
bool wb_fixture_visibility(void *ptr,int phase){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!testing || !window)return false;
    switch(phase){
        case 1:{
            if(!NSApp.active || !window.keyWindow || window.attachedSheet)return false;
            dispatch_async(dispatch_get_main_queue(),^{ if(NSApp.active && window.keyWindow)wb_show_terminals(); });
            return true;
        }
        case 2:
            return NSApp.hidden && !NSApp.active && wbHiddenKey==window && [wbHiddenWindows.allObjects containsObject:window];
        case 3:{
            if(!NSApp.hidden || NSApp.active)return false;
            dispatch_async(dispatch_get_main_queue(),^{ if(NSApp.hidden && !NSApp.active)wb_show_terminals(); });
            return true;
        }
        case 4:
            return !NSApp.hidden && NSApp.active && window.keyWindow && !wbHiddenWindows && !wbHiddenKey;
        case 5:
            return NSApp.hidden && ![wbHiddenWindows.allObjects containsObject:window];
    }
    return false;
}
bool wb_fixture_miniaturized(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    return testing && window.miniaturized;
}
#endif
// A sheet and any nested confirmation belong to their top-level editor.
bool wb_attached_sheet(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    return window.attachedSheet!=nil;
}
int wb_project_focus(void *ptr){
    NSWindow *owner=NSApp.keyWindow;
    if(!NSApp.active || !owner)return 0;
    while(owner.sheetParent)owner=owner.sheetParent;
    return owner==[(__bridge NSView *)ptr window]?1:2;
}
void wb_focus_project(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    // GPUI schedules makeKeyAndOrderFront after the event handler.
    if(window.miniaturized)[window deminiaturize:nil];
    if(window.tabGroup)window.tabGroup.selectedWindow=window;
}
void wb_visible_size(void *ptr,float *dims){
    NSScreen *screen=[(__bridge NSView *)ptr window].screen ?: NSScreen.mainScreen;
    if(screen){
        dims[0]=screen.visibleFrame.size.width;
        dims[1]=screen.visibleFrame.size.height;
    }
}

// A new sheet may be requested before AppKit delivers the previous completion.
static char wbClosePrompt;
static void wbPresentPrompt(NSWindow *window,NSAlert *alert,NSMutableDictionary *ticket,BOOL saveFirst,BOOL discard){
    if(objc_getAssociatedObject(window,&wbClosePrompt)!=ticket)return;
    if(!window.visible || (window.attachedSheet && !discard)){ticket[@"response"]=@1;return;}
    ticket[@"sheet"]=alert.window;
#ifdef WB_FIXTURES
    if(testing)ticket[@"alert"]=alert;
#endif
    __block id escapeMonitor=nil;
    [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse code){
        if(escapeMonitor){[NSEvent removeMonitor:escapeMonitor];escapeMonitor=nil;}
        [ticket removeObjectForKey:@"sheet"];
#ifdef WB_FIXTURES
        if(testing) fprintf(stderr,"Prompt finished discard=%d code=%ld live=%d\n",discard,(long)code,objc_getAssociatedObject(window,&wbClosePrompt)==ticket);
        [ticket removeObjectForKey:@"alert"];
#endif
        if(objc_getAssociatedObject(window,&wbClosePrompt)!=ticket)return;
        // AppKit aborts attached sheets before consulting the termination
        // delegate. A second Quit is not a response to a pending question.
        if(code==NSModalResponseAbort){
            dispatch_async(dispatch_get_main_queue(),^{
                wbPresentPrompt(window,alert,ticket,saveFirst,discard);
            });
            return;
        }
        ticket[@"response"]=(discard && code==NSAlertSecondButtonReturn)?@3:
            (code==(saveFirst?NSAlertFirstButtonReturn:NSAlertSecondButtonReturn)?@2:@1);
    }];
    // NSAlert lays out its buttons when presenting and may remove Escape from
    // the default cell. In a destructive prompt both Return and Escape cancel.
    if(!saveFirst && !discard && alert.buttons.lastObject.hasDestructiveAction){
        // A default button gets Return. Giving that same button an Escape
        // equivalent can remove its default status. Route Escape only while
        // this particular confirmation sheet is attached to its owner.
        alert.window.defaultButtonCell=alert.buttons.firstObject.cell;
        __weak NSWindow *owner=window;
        __weak NSWindow *sheet=alert.window;
        __weak NSButton *cancel=alert.buttons.firstObject;
        escapeMonitor=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *event){
            NSWindow *target=sheet;
            if(!target || event.window!=target || owner.attachedSheet!=target || event.keyCode!=53 ||
               (event.modifierFlags&(NSEventModifierFlagControl|NSEventModifierFlagOption|NSEventModifierFlagCommand|NSEventModifierFlagShift)))return event;
#ifdef WB_FIXTURES
            if(testing)ticket[@"escapeHandled"]=@YES;
#endif
            if(!event.isARepeat)dispatch_async(dispatch_get_main_queue(),^{
                if(owner.attachedSheet==target)[cancel performClick:nil];
            });
            return nil;
        }];
#ifdef WB_FIXTURES
        if(testing)ticket[@"escapeMonitor"]=@(escapeMonitor!=nil);
#endif
    }
}
bool wb_begin_close_prompt(void *ptr,const char *title,const char *body,const char *cancel,const char *confirm,bool saveFirst,bool destructive,const char *discard){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!window || !window.visible || (window.attachedSheet && !discard) || objc_getAssociatedObject(window,&wbClosePrompt))return false;
    NSString *discardLabel=discard?[NSString stringWithUTF8String:discard]:nil;
    NSString *message=[NSString stringWithUTF8String:title];
    NSString *detail=[NSString stringWithUTF8String:body];
    NSString *dismiss=[NSString stringWithUTF8String:cancel],*accept=[NSString stringWithUTF8String:confirm];
    NSMutableDictionary *ticket=[@{@"response":@0,@"saveFirst":@(saveFirst)} mutableCopy];
    objc_setAssociatedObject(window,&wbClosePrompt,ticket,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    // A branch sheet may be ending. NSWindow queues a new sheet until
    // its predecessor has detached, without nesting a modal run loop.
    dispatch_async(dispatch_get_main_queue(),^{
        if(objc_getAssociatedObject(window,&wbClosePrompt)!=ticket)return;
        if(!window.visible || (window.attachedSheet && !discardLabel)){ticket[@"response"]=@1;return;}
        NSAlert *alert=[NSAlert new];
        alert.alertStyle=NSAlertStyleWarning;
        alert.messageText=message;
        alert.informativeText=detail;
        NSButton *first=[alert addButtonWithTitle:saveFirst?accept:dismiss];
        NSButton *second=[alert addButtonWithTitle:discardLabel ?: (saveFirst?dismiss:accept)];
        if(discardLabel){
            NSButton *third=[alert addButtonWithTitle:dismiss];
            third.keyEquivalent=@"\e";
        }
        if(destructive){
            second.hasDestructiveAction=YES;
            first.keyEquivalent=@"\e";
        }
        if(saveFirst && !discardLabel)second.keyEquivalent=@"\e";
        alert.window.defaultButtonCell=first.cell;
        ticket[@"discard"]=@(discardLabel!=nil);
        wbPresentPrompt(window,alert,ticket,saveFirst,discardLabel!=nil);
    });
    return true;
}
#ifdef WB_FIXTURES
bool wb_fixture_terminal_alert(void *ptr,bool tab){
    NSWindow *window=[(__bridge NSView *)ptr window];
    NSAlert *alert=objc_getAssociatedObject(window,&wbClosePrompt)[@"alert"];
    if(!testing || !alert || alert.window!=window.attachedSheet || !alert.window.visible ||
       alert.buttons.count!=2 || alert.alertStyle!=NSAlertStyleWarning ||
       alert.window.defaultButtonCell!=alert.buttons.firstObject.cell)return false;
    NSString *cancel=wb_english()?@"Cancel":@"取消", *close=wb_english()?@"Close":@"关闭";
    NSString *title=tab?(wb_english()?@"Close Terminal Tab?":@"关闭终端标签页？"):
        (wb_english()?@"Close Terminal?":@"关闭终端？");
    NSString *detail=tab?(wb_english()?@"Any running processes in this tab will be terminated.":@"此标签页内运行中的进程将终止。"):
        (wb_english()?@"The terminal still has a running process. If you close the terminal the process will be killed.":@"终端内还有进程在运行。关闭终端将终止该进程。");
    return [alert.messageText isEqual:title] && [alert.informativeText isEqual:detail] &&
        [alert.buttons.firstObject.title isEqual:(tab?cancel:close)] &&
        [alert.buttons.lastObject.title isEqual:(tab?close:cancel)];
}
bool wb_fixture_window_alert(void *ptr,int kind,uintptr_t button) {
    NSWindow *owner=[(__bridge NSView *)ptr window];
    NSDictionary *ticket=objc_getAssociatedObject(owner,&wbClosePrompt);
    NSAlert *alert=ticket[@"alert"];
    if(!testing || !getenv("WB_WINDOW_CLOSE_TEST") || !alert || alert.window!=owner.attachedSheet ||
       !alert.window.visible || alert.alertStyle!=NSAlertStyleWarning ||
       alert.window.defaultButtonCell!=alert.buttons.firstObject.cell)return false;
    NSString *title, *detail;
    NSArray<NSString *> *labels;
    switch(kind){
        case 1:
            title=@"关闭窗口？";
            detail=@"此窗口中的所有终端会话都将终止。";
            labels=@[@"关闭",@"取消"];
            break;
        case 2:
            title=@"有 2 个窗口中仍有进程在运行。要在关闭前检查这些窗口吗？";
            detail=@"如果跳过窗口检查，所有运行中的进程都将终止。";
            labels=@[@"检查窗口…",@"关闭",@"取消"];
            break;
        case 3:
            title=@"关闭所有窗口？";
            detail=@"所有终端会话都将终止。";
            labels=@[@"关闭所有窗口",@"取消"];
            break;
        case 4:
            title=@"关闭“后台终端😀”？";
            detail=@"此标签页内运行中的进程将终止。";
            labels=@[@"取消",@"关闭"];
            break;
        default:return false;
    }
    if(button>=labels.count || ![alert.messageText isEqual:title] || ![alert.informativeText isEqual:detail] ||
       ![[alert.buttons valueForKey:@"title"] isEqual:labels] ||
       (kind!=4 && ![alert.buttons.lastObject.keyEquivalent isEqual:@"\e"])) {
        fprintf(stderr,"Window sheet mismatch kind=%d count=%lu title=%s\n",kind,
            (unsigned long)alert.buttons.count,alert.messageText.UTF8String);
        return false;
    }
    dispatch_async(dispatch_get_main_queue(),^{
        if(objc_getAssociatedObject(owner,&wbClosePrompt)!=ticket || alert.window!=owner.attachedSheet)return;
        fprintf(stderr,"Window sheet clicked kind=%d index=%lu\n",kind,(unsigned long)button);
        [alert.buttons[button] performClick:nil];
    });
    return true;
}
bool wb_fixture_quit_alert(void *ptr,int kind){
    NSWindow *window=[(__bridge NSView *)ptr window];
    NSDictionary *ticket=objc_getAssociatedObject(window,&wbClosePrompt);
    NSAlert *alert=ticket[@"alert"];
    if(!testing||!alert||alert.window!=window.attachedSheet||!alert.window.visible)return false;
    NSArray<NSString *> *expected=kind==1?@[@"终止",@"取消"]:
        kind==2?@[@"检查窗口…",@"终止进程",@"取消"]:@[@"保存",@"放弃",@"取消"];
    if(alert.buttons.count!=expected.count || alert.buttons.firstObject.cell!=alert.window.defaultButtonCell ||
       ![alert.buttons.lastObject.keyEquivalent isEqual:@"\e"] || !alert.messageText.length ||
       (kind!=3&&!alert.informativeText.length))return false;
    for(NSUInteger n=0;n<expected.count;n++)
        if(![alert.buttons[n].title isEqualToString:expected[n]])return false;
    return true;
}
bool wb_fixture_clipboard_clear(void *ptr,bool accept){
    NSWindow *window=[(__bridge NSView *)ptr window];
    NSDictionary *ticket=objc_getAssociatedObject(window,&wbClosePrompt);
    NSAlert *alert=ticket[@"alert"];
    if(testing)fprintf(stderr,"Clear sheet panel=%d attached=%d visible=%d default=%d destructive=%d key=%d title=%s button=%s\n",
        [window isKindOfClass:NSPanel.class],alert && alert.window==window.attachedSheet,alert.window.visible,
        alert.buttons.firstObject.cell==alert.window.defaultButtonCell, alert.buttons.lastObject.hasDestructiveAction,
        alert.buttons.firstObject.keyEquivalent.length?[alert.buttons.firstObject.keyEquivalent characterAtIndex:0]:0,
        alert.messageText.UTF8String,alert.buttons.lastObject.title.UTF8String);
    BOOL valid=testing && [window isKindOfClass:NSPanel.class] && alert && alert.window==window.attachedSheet &&
        alert.window.visible && alert.buttons.count==2 && alert.buttons.firstObject.cell==alert.window.defaultButtonCell &&
        !alert.buttons.firstObject.hasDestructiveAction && alert.buttons.lastObject.hasDestructiveAction &&
        [ticket[@"escapeMonitor"] boolValue] &&
        [alert.messageText isEqual:wb_english()?@"Clear Clipboard History?":@"清空剪贴板历史？"] &&
        [alert.buttons.lastObject.title isEqual:wb_english()?@"Clear History":@"清空历史"];
    if(!valid)return false;
    if(accept){
        dispatch_async(dispatch_get_main_queue(),^{
            if(window.attachedSheet==alert.window)[alert.buttons.lastObject performClick:nil];
        });
        return true;
    }
    NSEvent *escape=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
        timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:alert.window.windowNumber context:nil
        characters:@"\e" charactersIgnoringModifiers:@"\e" isARepeat:NO keyCode:53];
    [NSApp sendEvent:escape];
    // The next fixture step independently checks the callback, history
    // contents and successful presentation of a second confirmation.
    BOOL handled=[ticket[@"escapeHandled"] boolValue];
    fprintf(stderr,"Clear sheet escape=%d\n",handled);
    return handled;
}
bool wb_fixture_git_alert(void *ptr,const char *expected,bool destructive){
    NSWindow *window=[(__bridge NSView *)ptr window];
    NSDictionary *ticket=objc_getAssociatedObject(window,&wbClosePrompt);
    NSAlert *alert=ticket[@"alert"];
    if(!testing || !alert || alert.window!=window.attachedSheet || alert.buttons.count!=2)return false;
    BOOL valid=(!destructive || (alert.window.defaultButtonCell==alert.buttons.firstObject.cell &&
        [ticket[@"escapeMonitor"] boolValue])) &&
        [alert.messageText containsString:[NSString stringWithUTF8String:expected]] &&
        alert.informativeText.length && !alert.buttons.firstObject.hasDestructiveAction &&
        alert.buttons.lastObject.hasDestructiveAction==destructive &&
        [alert.buttons.firstObject.title isEqualToString:wb_english()?@"Cancel":@"取消"] &&
        [alert.buttons.lastObject.title isEqualToString:wb_english()?@"Continue":@"继续"];
    fprintf(stderr,"Git confirmation destructive=%d attached=1 valid=%d\n",destructive,valid);
    return valid;
}
#endif
int wb_close_prompt(void *ptr,int op){
    NSWindow *window=[(__bridge NSView *)ptr window];
    NSDictionary *ticket=objc_getAssociatedObject(window,&wbClosePrompt);
    if(!ticket)return -1;
    NSWindow *sheet=ticket[@"sheet"];
    int response=[ticket[@"response"] intValue];
#ifdef WB_FIXTURES
    if(testing && op>=2){
        if(!sheet || sheet!=window.attachedSheet || !sheet.defaultButtonCell){
            fprintf(stderr,"Prompt action rejected op=%d sheet=%d attached=%d default=%d\n",op,sheet!=nil,sheet==window.attachedSheet,sheet.defaultButtonCell!=nil);
            return -1;
        }
        BOOL saveFirst=[ticket[@"saveFirst"] boolValue];
        BOOL discard=[ticket[@"discard"] boolValue];
        if(op==4 && !discard)return -1;
        NSModalResponse choice=discard?(op==2?NSAlertThirdButtonReturn:(op==4?NSAlertSecondButtonReturn:NSAlertFirstButtonReturn)):
            (((op==2)!=saveFirst)?NSAlertFirstButtonReturn:NSAlertSecondButtonReturn);
        if(op==2 && !saveFirst && ![sheet.defaultButtonCell.title isEqualToString:wb_english()?@"Cancel":@"取消"]){
            fprintf(stderr,"Prompt action rejected op=%d default=%s expected=%s\n",op,sheet.defaultButtonCell.title.UTF8String,wb_english()?"Cancel":"取消");
            return -1;
        }
        dispatch_async(dispatch_get_main_queue(),^{
            if(objc_getAssociatedObject(window,&wbClosePrompt)==ticket && sheet==window.attachedSheet)
                [window endSheet:sheet returnCode:choice];
        });
        return 0;
    }
#endif
    if(op==1){
        objc_setAssociatedObject(window,&wbClosePrompt,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        if(sheet)dispatch_async(dispatch_get_main_queue(),^{
            if([window.sheets containsObject:sheet])[window endSheet:sheet returnCode:NSModalResponseCancel];
        });
    }
    return response;
}

// A GPUI attachment owns its entire lifetime. Never remove its view by hand.
bool wb_detached_terminal(void *ptr){
    NSView *v=(__bridge NSView *)ptr;
    return v && !v.superview && !v.window;
}
NSInteger wb_split_destination(void *ptr,double *x,double *y){
    NSView *v=(__bridge NSView *)ptr;
    if(!v.window)return -1;
    NSPoint local=NSMakePoint(*x,v.isFlipped?*y:NSHeight(v.bounds)-*y);
    NSPoint screen=[v.window convertPointToScreen:[v convertPoint:local toView:nil]];
    for(NSWindow *w in NSApp.orderedWindows){
        if(!w.visible || w.miniaturized || w.ignoresMouseEvents || !NSPointInRect(screen,w.frame))continue;
        if(w==v.window||w.attachedSheet||!w.contentView)return -1;
        NSPoint point=[w.contentView convertPoint:[w convertPointFromScreen:screen] fromView:nil];
        if(!NSPointInRect(point,w.contentView.bounds))return -1;
        *x=point.x;
        *y=w.contentView.isFlipped?point.y:NSHeight(w.contentView.bounds)-point.y;
        return w.windowNumber;
    }
    *x=screen.x;*y=screen.y;
    return 0;
}
void wb_position_split(void *ptr,double x,double y){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w)return;
    NSRect frame=w.frame;
    frame.origin=NSMakePoint(x-NSWidth(frame)/2,y-NSHeight(frame)+12);
    for(NSScreen *s in NSScreen.screens)if(NSPointInRect(NSMakePoint(x,y),s.frame)){
        frame=[w constrainFrameRect:frame toScreen:s];break;
    }
    dispatch_async(dispatch_get_main_queue(),^{if(w.visible)[w setFrameOrigin:frame.origin];});
}
#ifdef WB_FIXTURES
bool wb_fixture_drop_point(void *ptr,NSInteger number,double *x,double *y){
    if(!testing)return false;
    NSView *from=(__bridge NSView *)ptr;
    NSWindow *to=[NSApp windowWithWindowNumber:number];
    if(!from.window||!to.contentView||from.window==to)return false;
    NSRect area=to.contentView.bounds;
    for(int i=0;i<6;i++)for(int j=0;j<5;j++){
        NSPoint local=NSMakePoint((i+0.5)*NSWidth(area)/6,(j+0.5)*NSHeight(area)/5);
        NSPoint screen=[to convertPointToScreen:[to.contentView convertPoint:local toView:nil]];
        if(NSPointInRect(screen,from.window.frame))continue;
        NSPoint p=[from convertPoint:[from.window convertPointFromScreen:screen] fromView:nil];
        double a=p.x,b=from.isFlipped?p.y:NSHeight(from.bounds)-p.y;
        *x=a;*y=b;
        if(wb_split_destination(ptr,&a,&b)==number)return true;
    }
    return false;
}
#endif
void wb_split_anchor(void *ptr,double *x,double *y){
    NSRect f=[(__bridge NSView *)ptr window].frame;
    *x=NSMidX(f);*y=NSMaxY(f)-12;
}

#ifdef WB_FIXTURES
bool wb_test_close_callbacks(void *ptr,bool all){
    NSWindow *w=[(__bridge NSView *)ptr window];
    NSArray<NSWindow *> *tabs=w.tabGroup.windows.copy;
    if(!testing || (!getenv("WB_WINDOW_UNDO_TEST")&&!getenv("WB_WINDOW_CLOSE_TEST")) || tabs.count!=2 || w!=tabs.lastObject)return false;
    dispatch_async(dispatch_get_main_queue(),^{
        if(![w.tabGroup.windows isEqual:tabs])return;
        for(NSWindow *tab in tabs){
            if(![tab.delegate respondsToSelector:@selector(windowShouldClose:)])return;
            if([tab.delegate windowShouldClose:tab]){
                fprintf(stderr,"Unexpected immediate close from grouped delegate\n");
                return;
            }
            if(!all)break;
        }
    });
    return true;
}
bool wb_test_perform_close(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!testing || !window.visible)return false;
    const char *scenario=getenv("WB_CATALOG_TEST");
    if(getenv("WB_STRIP_TEST") || (scenario && !strncmp(scenario,"quit-",5))){
        WBProjectControls *group=objc_getAssociatedObject(window.contentView,&wbProjectControlsKey);
        NSButton *button=(NSButton *)group.subviews.firstObject;
        if(!button || button.hiddenOrHasHiddenAncestor || !button.enabled)return false;
        dispatch_async(dispatch_get_main_queue(),^{
            if(window.visible && button.window==window && !window.attachedSheet)[button performClick:nil];
        });
        return true;
    }
    if(!getenv("WB_PROJECT_REQUEST")&&!getenv("WB_WINDOW_UNDO_TEST"))return false;
    dispatch_async(dispatch_get_main_queue(),^{
        if(window.visible)[window performClose:nil];
    });
    return true;
}
#endif
