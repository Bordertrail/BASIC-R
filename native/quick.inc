// Window presentation only. The GPUI window and PTY are owned by Rust.
static __weak NSWindow *wbQuick;
static __weak NSWindow *wbQuickPrevious;
static NSRunningApplication *wbQuickPreviousApp;
static NSUInteger wbQuickEpoch;
static NSString *wbQuickPosition;
static bool wbQuickRemain,wbQuickDock;
static NSTimeInterval wbQuickSpaceChange;
static void wbAcquirePresentation(BOOL);
static void wbReleasePresentation(BOOL);
static NSRect wbQuickNormalFrame(NSWindow *);
static bool wbIsFullscreen(NSWindow *);
static void wbExitQuickFullscreen(NSWindow *);
static bool wbQuickShowing,wbQuickHide;

static double wbQuickDuration;

extern bool wb_quick_frame(const uint8_t *,double *,bool);
static bool wbQuickScreen(NSScreen *screen,NSSize *size,bool save){
    NSNumber *identifier=screen.deviceDescription[@"NSScreenNumber"];
    if(!identifier)return false;
    CFUUIDRef uuid=CGDisplayCreateUUIDFromDisplayID(identifier.unsignedIntValue);
    if(!uuid)return false;
    CFUUIDBytes bytes=CFUUIDGetUUIDBytes(uuid);
    CFRelease(uuid);
    double values[]={NSWidth(screen.frame),NSHeight(screen.frame),screen.backingScaleFactor,size->width,size->height};
    if(!wb_quick_frame((const uint8_t *)&bytes,values,save))return false;
    *size=NSMakeSize(values[3],values[4]);
    return true;
}
static void wbQuickRememberSize(NSWindow *w){
    if(!w || (w.styleMask&NSWindowStyleMaskFullScreen))return;
    NSSize size=wbQuickNormalFrame(w).size;
    wbQuickScreen(w.screen,&size,true);
}
void wb_quick_save_visible_size(void){
    if(wbQuickShowing && wbQuick.visible)wbQuickRememberSize(wbQuick);
}

bool wb_quick_visible(void){return wbQuick && wbQuickShowing;}
bool wb_quick_autohide(void){
    if(!wbQuickShowing || !wbQuickHide || wbQuick.attachedSheet || NSApp.modalWindow || wbQuick.keyWindow)return false;
    // Give a panel that follows the user to the new Space a chance to become key.
    NSTimeInterval now=NSProcessInfo.processInfo.systemUptime;
    if(!wbQuickRemain && wbQuickSpaceChange>0 && now-wbQuickSpaceChange<0.35){
        wbQuickSpaceChange=0;
        NSUInteger expected=wbQuickEpoch;
        dispatch_async(dispatch_get_main_queue(),^{
            if(expected==wbQuickEpoch && wbQuickShowing && wbQuick.onActiveSpace && !wbQuick.attachedSheet)
                [wbQuick makeKeyAndOrderFront:nil];
        });
        return false;
    }
    return true;
}
bool wb_quick_host(void *ptr){return wbQuick && [(__bridge NSView *)ptr window]==wbQuick;}

static NSString *wbQuickString(const char *key) {
    const char *value=NULL;
    if(!ghostty_config_get(wbBaseConfig,&value,key,strlen(key)) || !value)return @"";
    return [NSString stringWithUTF8String:value];
}
static void wbQuickConfigure(void){
    if(!wbQuick || !wbBaseConfig)return;
    wbQuickRemain=[wbQuickString("quick-terminal-space-behavior") isEqual:@"remain"];
    wbQuick.collectionBehavior=NSWindowCollectionBehaviorIgnoresCycle|NSWindowCollectionBehaviorFullScreenAuxiliary|
        (wbQuickRemain?NSWindowCollectionBehaviorMoveToActiveSpace:NSWindowCollectionBehaviorCanJoinAllSpaces);
    wbQuickHide=true;
    wbQuickDuration=0.2;
    ghostty_config_get(wbBaseConfig,&wbQuickHide,"quick-terminal-autohide",strlen("quick-terminal-autohide"));
    ghostty_config_get(wbBaseConfig,&wbQuickDuration,"quick-terminal-animation-duration",strlen("quick-terminal-animation-duration"));
}
// Respect the user's permanent Dock preference. Only acquire an application
// presentation option while this panel is actually key and overlaps the Dock.
static BOOL wbQuickDockConflict(NSRect full, NSRect visible, NSString *pos){
    bool side=[pos isEqual:@"left"] || [pos isEqual:@"right"];
    if([pos isEqual:@"center"])return NO;
    if(NSMinY(visible)-NSMinY(full)>1)return side || [pos isEqual:@"bottom"];
    if(NSMinX(visible)-NSMinX(full)>1 || NSMaxX(full)-NSMaxX(visible)>1)return !side;
    return NO;
}
static void wbQuickOwnDock(bool active){
    NSScreen *screen=wbQuick.screen;
    bool want=active && !testing && screen && wbQuickDockConflict(screen.frame,screen.visibleFrame,wbQuickPosition);
    if(want==wbQuickDock)return;
    wbQuickDock=want;
    if(want)wbAcquirePresentation(NO);else wbReleasePresentation(NO);
}
static void wbQuickRecenter(NSWindow *w){
    if(!wbQuickShowing || !wbBaseConfig || !w.visible || w.alphaValue!=1 || !w.screen || wbIsFullscreen(w))return;
    NSString *position=wbQuickPosition;
    bool side=[position isEqual:@"left"] || [position isEqual:@"right"];
    NSRect bounds=w.screen.visibleFrame,frame=w.frame;
    NSPoint origin=frame.origin;
    if(!side)origin.x=round(NSMidX(bounds)-NSWidth(frame)/2);
    if(side || [position isEqual:@"center"])origin.y=round(NSMidY(bounds)-NSHeight(frame)/2);
    if(!NSEqualPoints(origin,frame.origin))[w setFrameOrigin:origin];
}
static void wbQuickObserveScreens(void){
    static dispatch_once_t once;
    dispatch_once(&once,^{
        NSNotificationCenter *nc=NSNotificationCenter.defaultCenter;
        [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceActiveSpaceDidChangeNotification
            object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note){
                if(wbQuickShowing)wbQuickSpaceChange=NSProcessInfo.processInfo.systemUptime;
            }];
        [nc addObserverForName:NSWindowDidBecomeKeyNotification object:nil queue:NSOperationQueue.mainQueue
            usingBlock:^(NSNotification *note){
                if(note.object==wbQuick && wbQuickShowing)wbQuickOwnDock(true);
            }];
        [nc addObserverForName:NSWindowDidResignKeyNotification object:nil queue:NSOperationQueue.mainQueue
            usingBlock:^(NSNotification *note){
                if(note.object!=wbQuick || !wbQuickShowing || wbQuick.attachedSheet)return;
                if(NSApp.active)wbQuickPreviousApp=nil;
                wbQuickOwnDock(false);
            }];
        [nc addObserverForName:NSWindowWillCloseNotification object:nil queue:NSOperationQueue.mainQueue
            usingBlock:^(NSNotification *note){
                if(note.object!=wbQuick)return;
                wbQuickEpoch++;
                wbQuickOwnDock(false);
                wbQuickPosition=nil;
                wbQuickPreviousApp=nil;
                wbQuickPrevious=nil;
                wbQuickShowing=false;
                wbQuick=nil;
            }];
        [nc addObserverForName:NSApplicationDidChangeScreenParametersNotification object:NSApp
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note){
                // A display may change resolution and then switch back while
                // the terminal is hidden. Drop invalid sizes on either event.
                for(NSScreen *screen in NSScreen.screens){
                    NSSize size=NSZeroSize;
                    wbQuickScreen(screen,&size,false);
                }
            }];
        [nc addObserverForName:NSWindowDidResizeNotification object:nil
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note){
                static bool pending;
                if(pending || note.object!=wbQuick || !wbQuickShowing)return;
                pending=true;
                // A frame change synchronously re-enters GPUI. Let it finish
                // dispatching this event before moving the window.
                dispatch_async(dispatch_get_main_queue(),^{
                    pending=false;
                    wbQuickRecenter(wbQuick);
                });
            }];
    });
}
static CGFloat wbDimension(ghostty_quick_terminal_size_s value,CGFloat length,CGFloat fallback){
    switch(value.tag){
        case GHOSTTY_QUICK_TERMINAL_SIZE_PERCENTAGE:return length*value.value.percentage/100.;
        case GHOSTTY_QUICK_TERMINAL_SIZE_PIXELS:return value.value.pixels;
        default:return fallback;
    }
}

static NSSize wbQuickDimensions(NSSize canvas,NSString *position,ghostty_config_quick_terminal_size_s spec){
    bool center=[position isEqual:@"center"];
    bool horizontal=[position isEqual:@"left"] || [position isEqual:@"right"] || (center && canvas.width>=canvas.height);
    CGFloat w=canvas.width,h=canvas.height;
    CGFloat major=wbDimension(spec.primary,horizontal?w:h,center?800:400);
    CGFloat minor=wbDimension(spec.secondary,horizontal?h:w,center?400:(horizontal?h:w));
    return horizontal?NSMakeSize(major,minor):NSMakeSize(minor,major);
}

static NSRect wbQuickLayout(NSRect bounds,NSSize size,NSString *pos,bool hidden){
    CGFloat width=MIN(bounds.size.width,MAX(220,round(size.width)));
    CGFloat height=MIN(bounds.size.height,MAX(120,round(size.height)));
    NSRect r=NSMakeRect(round(NSMidX(bounds)-width/2),round(NSMidY(bounds)-height/2),width,height);
    if([pos isEqual:@"left"])r.origin.x=NSMinX(bounds)-(hidden?width:0);
    else if([pos isEqual:@"right"])r.origin.x=NSMaxX(bounds)-(hidden?0:width);
    else if([pos isEqual:@"bottom"])r.origin.y=NSMinY(bounds)-(hidden?height:0);
    else if([pos isEqual:@"center"]){
        if(hidden)r.origin.y=NSMaxY(bounds)-width;
    }else r.origin.y=NSMaxY(bounds)-(hidden?0:height);
    return r;
}

static NSScreen *wbQuickFrames(NSRect *final){
    NSString *display=wbQuickString("quick-terminal-screen");
    NSScreen *screen=NSScreen.mainScreen ?: NSScreen.screens.firstObject;
    if([display isEqual:@"macos-menu-bar"])screen=NSScreen.screens.firstObject;
    if([display isEqual:@"mouse"]){
        for(NSScreen *s in NSScreen.screens)if(NSPointInRect(NSEvent.mouseLocation,s.frame)){ screen=s;break; }
    }
    NSRect bounds=screen.visibleFrame;
    NSString *position=wbQuickPosition ?: wbQuickString("quick-terminal-position");
    ghostty_config_quick_terminal_size_s spec={0};
    ghostty_config_get(wbBaseConfig,&spec,"quick-terminal-size",strlen("quick-terminal-size"));
    NSSize size=wbQuickDimensions(bounds.size,position,spec);
    wbQuickScreen(screen,&size,false);
    *final=wbQuickLayout(bounds,size,position,false);
    return screen;
}

void wb_quick_size(float *dimensions){
    NSRect frame;
    wbQuickFrames(&frame);
    dimensions[0]=NSWidth(frame);
    dimensions[1]=NSHeight(frame);
}

static void wbQuickMakeKey(NSWindow *w,NSUInteger epoch,unsigned retries){
    if(epoch!=wbQuickEpoch || w!=wbQuick || !w.visible || !wbQuickShowing || w.attachedSheet)return;
    [w makeKeyAndOrderFront:nil];
    if(w.keyWindow || !retries || testing)return;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,25*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        if(NSApp.active && (!NSApp.keyWindow || NSApp.keyWindow==w))
            wbQuickMakeKey(w,epoch,retries-1);
    });
}

void wb_quick_present(void *ptr,bool show){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w || (!show && (!wb_quick_host(ptr) || !wbQuickShowing)))return;
    if(show && wbQuick==w && wbQuickShowing)return;
    if(show)wbQuickObserveScreens();
    else if(w.visible)wbQuickRememberSize(w);
    if(w!=wbQuick)wbQuickPosition=wbQuickString("quick-terminal-position");
    wbQuick=w;
    wbQuickShowing=show;
    NSUInteger epoch=++wbQuickEpoch;
    dispatch_async(dispatch_get_main_queue(),^{
        if(epoch!=wbQuickEpoch || w!=wbQuick)return;
        NSRect frame;
        if(show){
            wbQuickSpaceChange=0;
            wbQuickPrevious=NSApp.keyWindow!=w?NSApp.keyWindow:nil;
            wbQuickPreviousApp=nil;
            if(!testing && !NSApp.active){
                NSRunningApplication *previous=NSWorkspace.sharedWorkspace.frontmostApplication;
                if(![previous.bundleIdentifier isEqual:NSBundle.mainBundle.bundleIdentifier])
                    wbQuickPreviousApp=previous;
            }
            if([w isKindOfClass:NSPanel.class]){
                w.styleMask=NSWindowStyleMaskNonactivatingPanel|NSWindowStyleMaskResizable|
                    NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable;
                ((NSPanel *)w).hidesOnDeactivate=NO;
                ((NSPanel *)w).becomesKeyOnlyIfNeeded=NO;
            }
            w.identifier=@"dev.rustworkbench.app.quickTerminal";
            [w setAccessibilitySubrole:NSAccessibilityFloatingWindowSubrole];
            w.restorable=NO;
            w.tabbingMode=NSWindowTabbingModeDisallowed;
            wbQuickConfigure();
            NSScreen *screen=wbQuickFrames(&frame);
            if(!screen){wbQuickShowing=false;return;}
            w.level=NSPopUpMenuWindowLevel;
            w.alphaValue=0;
            [w setFrame:wbQuickLayout(screen.visibleFrame,frame.size,wbQuickPosition,true) display:NO];
            [w makeKeyAndOrderFront:nil];
        }else{
            wbExitQuickFullscreen(w);
            wbQuickOwnDock(false);
            NSRunningApplication *previous=wbQuickPreviousApp;
            wbQuickPreviousApp=nil;
            if(!w.onActiveSpace || !w.screen){
                [w orderOut:nil];
                return;
            }
            // A click into a different app has already selected the user's
            // new target. Only an explicit dismissal should restore focus.
            if(!testing && previous && !previous.terminated && NSApp.active && w.keyWindow){
                wbQuickPrevious=nil;
                [previous activateWithOptions:0];
            }
            w.level=NSPopUpMenuWindowLevel;
            frame=wbQuickLayout(w.screen.visibleFrame,w.frame.size,wbQuickPosition,true);
        }
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx){
            ctx.duration=NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion?0:MAX(0,wbQuickDuration);
            ctx.timingFunction=[CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseIn];
            [[w animator] setFrame:frame display:YES];
            [[w animator] setAlphaValue:show?1:0];
        } completionHandler:^{
            if(epoch!=wbQuickEpoch || w!=wbQuick)return;
            if(show){
                // Keep input method candidate panels above the quick terminal.
                w.level=NSFloatingWindowLevel;
                if(!testing && !NSApp.active && wbQuickPreviousApp.active){
                    if(@available(macOS 14.0,*))[NSApp activate];
                    else [NSApp activateIgnoringOtherApps:YES];
                }
                if(!testing && (w.keyWindow || !NSApp.keyWindow || wbQuickPreviousApp.active))
                    wbQuickMakeKey(w,epoch,10);
            }else{
                bool restore=w.keyWindow && NSApp.active;
                [w orderOut:nil];
                if(restore && wbQuickPrevious.visible)[wbQuickPrevious makeKeyAndOrderFront:nil];
                wbQuickPrevious=nil;
            }
        }];
    });
}
void wb_quick_no_tabs(void *ptr,const char *title,const char *detail){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w || w.attachedSheet)return;
    NSAlert *alert=[NSAlert new];
    alert.messageText=[NSString stringWithUTF8String:title];
    alert.informativeText=[NSString stringWithUTF8String:detail];
    [alert addButtonWithTitle:wb_english()?@"OK":@"确定"];
    [alert beginSheetModalForWindow:w completionHandler:nil];
}

#ifdef WB_FIXTURES
bool wb_fixture_quick_layout(void) {
    @autoreleasepool{
        NSRect bounds=NSMakeRect(-1380,90,1200,800);
        NSSize size=NSMakeSize(600,300);
        NSArray *names=@[@"top",@"bottom",@"left",@"right",@"center"];
        const NSPoint visible[]={{-1080,590},{-1080,90},{-1380,340},{-780,340},{-1080,340}};
        const NSPoint hidden[]={{-1080,890},{-1080,-210},{-1980,340},{-180,340},{-1080,290}};
        for(NSUInteger i=0;i<names.count;i++){
            if(!NSEqualPoints(wbQuickLayout(bounds,size,names[i],false).origin,visible[i]))return false;
            if(!NSEqualPoints(wbQuickLayout(bounds,size,names[i],true).origin,hidden[i]))return false;
        }
        ghostty_config_quick_terminal_size_s spec={0};
        NSSize portrait=NSMakeSize(900,1600);
        if(!NSEqualSizes(wbQuickDimensions(portrait,@"center",spec),NSMakeSize(400,800)))return false;
        if(!NSEqualSizes(wbQuickDimensions(bounds.size,@"top",spec),NSMakeSize(1200,400)))return false;
        spec.primary.tag=GHOSTTY_QUICK_TERMINAL_SIZE_PERCENTAGE;
        spec.primary.value.percentage=25;
        spec.secondary.tag=GHOSTTY_QUICK_TERMINAL_SIZE_PIXELS;
        spec.secondary.value.pixels=333;
        if(!NSEqualSizes(wbQuickDimensions(portrait,@"center",spec),NSMakeSize(333,400)))return false;
        if(!NSEqualSizes(wbQuickDimensions(bounds.size,@"right",spec),NSMakeSize(300,333)))return false;
        NSRect bottom=NSMakeRect(-1380,150,1200,740),left=NSMakeRect(-1320,90,1140,800);
        return wbQuickDockConflict(bounds,bottom,@"right") && wbQuickDockConflict(bounds,bottom,@"bottom") &&
            !wbQuickDockConflict(bounds,bottom,@"top") && wbQuickDockConflict(bounds,left,@"top") &&
            !wbQuickDockConflict(bounds,left,@"left") && !wbQuickDockConflict(bounds,left,@"center");
    }
}
static bool wbQuickCheckCaret(NSWindow *w){
    if(![w.firstResponder isKindOfClass:WBTerminal.class])return false;
    WBTerminal *v=(WBTerminal *)w.firstResponder;
    if(!v.surface || v.hasMarkedText || v.hiddenOrHasHiddenAncestor)return false;
    [v setMarkedText:@"zhongwen" selectedRange:NSMakeRange(8,0) replacementRange:NSMakeRange(NSNotFound,0)];
    NSRect start=[v firstRectForCharacterRange:NSMakeRange(0,0) actualRange:NULL];
    NSRect end=[v firstRectForCharacterRange:NSMakeRange(8,0) actualRange:NULL];
    NSRect bounds=[w convertRectToScreen:[v convertRect:v.bounds toView:nil]];
    bool anchored=v.hasMarkedText && v.selectedRange.location==8 && NSHeight(start)>0 && NSHeight(end)>0 &&
        NSMinX(start)<NSMinX(end) && NSIntersectsRect(NSInsetRect(start,-0.5,0),bounds) &&
        NSIntersectsRect(NSInsetRect(end,-0.5,0),bounds);
    [v unmarkText];
    bool floating=w.level==NSFloatingWindowLevel;
    fprintf(stderr,"Quick composition anchor=%d floating=%d cleared=%d\n",anchored,floating,!v.hasMarkedText);
    return anchored && floating && !v.hasMarkedText;
}
bool wb_fixture_quick_resize(bool resize){
    static NSRect resized;
    static NSUInteger epoch;
    NSWindow *w=wbQuick;
    if(!testing || !w.visible || !w.screen)return false;
    if(resize){
        NSRect frame=w.frame;
        frame.size.height-=46;
        resized=frame;
        resized.origin.y=round(NSMidY(w.screen.visibleFrame)-NSHeight(frame)/2);
        epoch=wbQuickEpoch;
        dispatch_async(dispatch_get_main_queue(),^{
            if(w==wbQuick && wbQuickShowing)[w setFrame:frame display:YES];
        });
        return true;
    }
    bool original=epoch==wbQuickEpoch;
    NSRect frame=resized;
    if(!original)wbQuickFrames(&frame);
    bool matched=NSEqualRects(w.frame,resized) && NSEqualRects(frame,resized);
    fprintf(stderr,"Quick resize=%d matched=%d frame=%s expected=%s\n",original,matched,
        NSStringFromRect(w.frame).UTF8String,NSStringFromRect(resized).UTF8String);
    return matched && wbQuickCheckCaret(w);
}
bool wb_quick_check(void *ptr,bool show,uint32_t pixelsWide,uint32_t pixelsHigh){
    NSWindow *w=[(__bridge NSView *)ptr window];
    NSRect expected;
    wbQuickFrames(&expected);
    fprintf(stderr,"Quick frame=%s expected=%s visible=%d alpha=%.2f\n",
        NSStringFromRect(w.frame).UTF8String,NSStringFromRect(expected).UTF8String,w.visible,w.alphaValue);
    NSSize pixels=[w.contentView convertSizeToBacking:w.contentView.bounds.size];
    fprintf(stderr,"Quick backing=%.0fx%.0f floating=%d\n",pixels.width,pixels.height,w.level==NSFloatingWindowLevel);
    bool aligned=fabs(pixels.width-pixelsWide)<=2 && fabs(pixels.height-pixelsHigh)<=2;
    BOOL panel=[w isKindOfClass:NSPanel.class] && (w.styleMask&NSWindowStyleMaskNonactivatingPanel)
        && (w.styleMask&NSWindowStyleMaskResizable) && !(w.styleMask&NSWindowStyleMaskTitled) &&
        w.canBecomeMainWindow && w.canBecomeKeyWindow && !w.hidesOnDeactivate;
    fprintf(stderr,"Quick panel=%d normal=%d\n",panel,!wbIsFullscreen(w));
    if(!panel || wbIsFullscreen(w))return false;
    return show?(w.visible && w.level==NSFloatingWindowLevel && w.alphaValue==1 && NSEqualRects(w.frame,expected) && aligned):!w.visible;
}
#endif
