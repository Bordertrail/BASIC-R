// AppKit owns input-method composition; Ghostty owns the terminal layer and PTY.
// Only wake() may run off the main thread. Its queued work never captures a surface.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <WebKit/WebKit.h>
#import <QuartzCore/QuartzCore.h>
#import <ghostty.h>
#include <stdatomic.h>

// Match Ghostty's macOS path even when the Foundation home differs from HOME.
void wb_application_support(void *context,void (*receive)(void *,const uint8_t *,size_t)){
    @autoreleasepool {
        NSURL *url=[NSFileManager.defaultManager URLForDirectory:NSApplicationSupportDirectory
            inDomain:NSUserDomainMask appropriateForURL:nil create:NO error:nil];
        NSData *path=[url.path dataUsingEncoding:NSUTF8StringEncoding];
        if(path.length)receive(context,path.bytes,path.length);
    }
}
static ghostty_app_t engine;
// AppKit reads the fullscreen-menu preference while creating NSApplication.
// Register it before GPUI creates the application and its first main menu.
void wb_prepare_application(void){
    @autoreleasepool {
        [NSUserDefaults.standardUserDefaults registerDefaults:@{@"NSFullScreenMenuItemEverywhere":@NO}];
    }
}
static bool wbHasCommandLine;
bool wb_command_line(size_t argc,char **argv){
    if(engine || wbHasCommandLine || !argc || ghostty_init(argc,argv)!=GHOSTTY_SUCCESS)return false;
    wbHasCommandLine=true;
    ghostty_cli_try_action();
    return true;
}
static ghostty_config_t wbBaseConfig;
#ifdef WB_FIXTURES
static ghostty_config_t wbConfiguredCat;
static id<NSObject> wbTestActivity;
#endif
static ghostty_config_palette_s editorPalette;
static NSColor *wbBackground, *wbForeground, *wbHint;
static bool wbLight;
static ghostty_action_window_theme_e wbThemeOverride=GHOSTTY_ACTION_WINDOW_THEME_CONFIG;
static NSString *wbConfiguredTheme;
static NSAppearance *wbWindowStyle(void){
    switch(wbThemeOverride){
        case GHOSTTY_ACTION_WINDOW_THEME_SYSTEM:return nil;
        case GHOSTTY_ACTION_WINDOW_THEME_LIGHT:return [NSAppearance appearanceNamed:NSAppearanceNameAqua];
        case GHOSTTY_ACTION_WINDOW_THEME_DARK:return [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
        case GHOSTTY_ACTION_WINDOW_THEME_CONFIG:break;
        default:return nil;
    }
    if([wbConfiguredTheme isEqual:@"dark"])return [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    if([wbConfiguredTheme isEqual:@"light"])return [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    if(![wbConfiguredTheme isEqual:@"auto"])return nil;
    return [NSAppearance appearanceNamed:wbLight?NSAppearanceNameAqua:NSAppearanceNameDarkAqua];
}
extern void wb_opacity_config(double value);
extern void wb_toggle_opacity(void);
void wb_apply_blur(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!window || !engine || window.opaque)return;
    window.backgroundColor=[NSColor.whiteColor colorWithAlphaComponent:0.001];
    ghostty_set_window_background_blur(engine,(__bridge void *)window);
}
static void wbSyncTheme(ghostty_config_t finalized){
    if(finalized){
        double opacity=1;
        ghostty_config_get(finalized,&opacity,"background-opacity",strlen("background-opacity"));
        wb_opacity_config(opacity);
        const char *name=NULL;
        if(ghostty_config_get(finalized,&name,"window-theme",strlen("window-theme"))&&name)
            wbConfiguredTheme=[NSString stringWithUTF8String:name];
        else wbConfiguredTheme=nil;
    }
    NSAppearance *appearance=wbWindowStyle();
    NSApp.appearance=appearance;
    // Retired GPUI windows can remain in NSApp.windows until AppKit drains.
    for(NSWindow *w in NSApp.windows){
        if(w.delegate && w.canBecomeMainWindow)w.appearance=appearance;
    }
}

static NSColor *wbRGB(uint32_t rgb){
    return [NSColor colorWithSRGBRed:((rgb>>16)&255)/255. green:((rgb>>8)&255)/255. blue:(rgb&255)/255. alpha:1];
}
static uint32_t wbPackedColor(NSColor *color){
    NSColor *c=[color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if(!c)return 0;
    return ((uint32_t)round(c.redComponent*255)<<16)|((uint32_t)round(c.greenComponent*255)<<8)|(uint32_t)round(c.blueComponent*255);
}
static atomic_bool pending;
static unsigned created, released;
#ifdef WB_FIXTURES
static bool testing;
#else
static const bool testing=false;
#endif
// GPUI can keep AppKit's event loop nested inside a dispatch callback.
// Common modes also service these blocks while a resize gesture tracks.
static void wbPresentationBlock(void (^work)(void)) {
    CFRunLoopRef loop=CFRunLoopGetMain();
    CFRunLoopPerformBlock(loop,kCFRunLoopCommonModes,work);
    CFRunLoopWakeUp(loop);
}
static void wake(void *unused) {
    if (atomic_exchange(&pending, true)) return;
    wbPresentationBlock(^{
        static bool ticking,again;
        atomic_store(&pending, false);
        if(!engine)return;
        // A sheet may start another loop during a tick. Preserve that wake
        // without recursively entering the same Ghostty mailbox.
        if(ticking){again=true;return;}
        ticking=true;
        ghostty_app_tick(engine);
        ticking=false;
        if(again){again=false;wake(NULL);}
    });
}
@class WBInspector, WBClip, WBScrollOverlay;
@interface WBTerminal : NSView <NSTextInputClient>
@property(nonatomic,readonly) BOOL gpuiAccessibilityFocusRequested;
@property(nonatomic) ghostty_surface_t surface;
@property(nonatomic) uint64_t faceEpoch;
@property(nonatomic,strong) WBClip *clip;
@property(nonatomic,weak) WBInspector *inspectorView;
@property(nonatomic) int inspectorRequest;
@property(nonatomic,weak) NSWindow *fixtureWindow;
@property(nonatomic,copy) NSString *startingDirectory,*reportedDirectory;
@property(nonatomic,copy) NSString *marked,*pendingName,*pendingTab,*titleResponse;
@property(nonatomic) BOOL responseTab,supportsHostActions;
@property(nonatomic,strong) NSMutableArray<NSString *> *hostActions;
@property(nonatomic) NSRange selection;
@property(nonatomic) unichar leadSurrogate;
@property(nonatomic) NSSize initialSize,pendingResize;
@property(nonatomic,strong) NSMutableArray<NSString *> *keyCommits;
@property(nonatomic,strong) NSMutableIndexSet *commandPresses;
// AppKit can turn a key equivalent into a selector before keyDown:.
@property(nonatomic) NSTimeInterval pendingCommandTime;
@property(nonatomic) unsigned short pendingCommandCode;
@property(nonatomic) NSEventModifierFlags pendingCommandFlags;
@property(nonatomic) BOOL pathPressed;
// Mouse-reporting TUIs draw their own selections. Remember only the gesture,
// never the terminal contents or a copy from the system pasteboard.
@property(nonatomic) NSPoint tuiPress,tuiRelease;
@property(nonatomic) BOOL tuiSelection;
@property(nonatomic,copy) NSString *projectRoot,*pathResult,*hoverLink;
@property(nonatomic) size_t pathLine,pathColumn;
@property(nonatomic) BOOL exited,locked,passwordInput;
@property(nonatomic,strong) WBScrollOverlay *scrollOverlay;
@property(atomic) ghostty_action_scrollbar_s scrollState;
@property(nonatomic) uint64_t findResizeRows;
@property(nonatomic) BOOL scrollPending;
@property(nonatomic,strong) NSTrackingArea *mouseArea;
@property(nonatomic,strong) NSCursor *pointer;
@property(nonatomic) BOOL inside,hoverFocus;
@property(nonatomic) uint64_t dropProcess;
#ifdef WB_FIXTURES
@property(nonatomic) NSUInteger leftPressCount,leftReleaseCount;
#endif
@property(nonatomic) NSInteger pressureStage;
@property(nonatomic) BOOL bell,commandFinished,parked,paneHidden;
@property(nonatomic) uint8_t presentRequested;
#ifdef WB_FIXTURES
@property(nonatomic) NSUInteger modifierCount;
@property(nonatomic) BOOL offscreenScroll;
#endif
@property(nonatomic,strong) NSMutableSet<NSString *> *notifications;
#ifdef WB_FIXTURES
@property(nonatomic,strong) id lastNotice;
#endif
@property(nonatomic) BOOL imeTest;
@property(nonatomic) unsigned marks,commits,rects,invalidRects,stable;
@property(nonatomic) NSUInteger lastCount;
@property(nonatomic,copy) NSString *axContent;
@property(nonatomic,strong) NSAccessibilityElement *axProgress;
@property(nonatomic) NSTimeInterval axCachedAt;
@property(nonatomic) NSUInteger axSelection;
- (void)wbSelectionChanged;
@property(nonatomic) BOOL searchEnded,servicePane,unhealthy,cursorHidden;
@property(nonatomic) uint64_t exitTime;
@property(nonatomic) uint32_t exitCode,exitThreshold,surfaceBackground;
#ifdef WB_FIXTURES
@property(nonatomic,strong) NSData *testExport;
@property(nonatomic,copy) NSString *testCommit,*testReplay;
@property(nonatomic,copy) NSSet<NSNumber *> *imeBaseline;
@property(nonatomic,weak) NSTextField *imePeer;
@property(nonatomic) CGFloat candidateCompact,candidateExpanded;
#endif
@property(nonatomic) NSSize lastGeometry;
@property(nonatomic) NSTimeInterval firstGeometryAt,geometryAt,focusedAt;
@property(nonatomic) NSInteger searchTotal,searchSelected;
@property(nonatomic,copy) NSString *previousInput;
- (void)syncSize;
- (void)syncVisibility;
- (void)shutdown;
@end
#include "path.inc"
bool wb_english(void);
#include "terminal_links.inc"
#include "terminal_pointer.inc"
#include "terminal_scroll.inc"
#include "terminal_notifications.inc"
#include "terminal_status.inc"
#include "terminal_scheme.inc"
#include "terminal_drag.inc"
#include "overview_thumbnail.inc"
#include "secure.inc"
static void wbWakeWindow(NSWindow *window);
#include "split.inc"
#include "quick.inc"
#include "decorations.inc"
static void wbRestoreUpdateAccessory(NSWindow *w);
#include "fullscreen.inc"
#include "global.inc"
const char *wb_update_channel(void){
    const char *value=NULL;
    const char *key="auto-update-channel";
    return wbBaseConfig && ghostty_config_get(wbBaseConfig,&value,key,strlen(key))?value:NULL;
}
#include "updates.inc"
void wb_show_terminals(void);
#include "app_icon.inc"
static void wbDockIcon(ghostty_config_t cfg){
    const char *visibility=NULL, *keyName="macos-hidden";
    if(ghostty_config_get(cfg,&visibility,keyName,strlen(keyName)) && visibility){
        NSApplicationActivationPolicy policy=!strcmp(visibility,"always")?
            NSApplicationActivationPolicyAccessory:NSApplicationActivationPolicyRegular;
        if(NSApp.activationPolicy!=policy && ![NSApp setActivationPolicy:policy])
            NSLog(@"Could not change application visibility");
    }
    wbLoadIcon(cfg);
}
static NSString *wbTriggerLabel(ghostty_input_trigger_s);
extern uint16_t wb_ax_progress(void *);
extern void wb_progress(void *,uint8_t,int8_t);
static bool wbProgressEnabled=true;
extern void wb_keys(void *, uint8_t, const void *, size_t);
extern void wb_link_hover(void *, const uint8_t *, size_t);
static bool action(ghostty_app_t app, ghostty_target_s target, ghostty_action_s event) {
    if(event.tag==GHOSTTY_ACTION_OPEN_URL){
        if(target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface)
            wbOpenTerminalLink((__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface),event.action.open_url);
        // Reject unhandled links here as well. Returning false runs the platform fallback.
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_SCROLLBAR && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        wbScheduleScrollbar((__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface),event.action.scrollbar);
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_PROGRESS_REPORT && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        ghostty_action_progress_report_s report=event.action.progress_report;
        wb_progress(ghostty_surface_userdata(target.target.surface),wbProgressEnabled?(uint8_t)report.state:0,report.progress);
        return true;
    }
    if((event.tag==GHOSTTY_ACTION_MOUSE_VISIBILITY || event.tag==GHOSTTY_ACTION_MOUSE_SHAPE) &&
       target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        if(event.tag==GHOSTTY_ACTION_MOUSE_VISIBILITY){
            v.cursorHidden=event.action.mouse_visibility==GHOSTTY_MOUSE_HIDDEN;
            if(v.window.keyWindow && v.window.firstResponder==v)
                [NSCursor setHiddenUntilMouseMoves:event.action.mouse_visibility==GHOSTTY_MOUSE_HIDDEN];
        }else{
            NSCursor *cursor=wbTerminalCursor(event.action.mouse_shape);
            if(cursor && cursor!=v.pointer){
                v.pointer=cursor;
                [v.window invalidateCursorRectsForView:v];
                if(v.inside && v.window.keyWindow)[cursor set];
            }
        }
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_TOGGLE_BACKGROUND_OPACITY && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        if(v.window && !(v.window.styleMask&NSWindowStyleMaskFullScreen))wb_toggle_opacity();
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_SET_WINDOW_THEME){
        ghostty_action_window_theme_e theme=event.action.set_window_theme;
        dispatch_async(dispatch_get_main_queue(),^{wbThemeOverride=theme;wbSyncTheme(NULL);});
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_RENDER_INSPECTOR)return true;
    if ((event.tag == GHOSTTY_ACTION_KEY_TABLE || event.tag == GHOSTTY_ACTION_KEY_SEQUENCE) &&
        target.tag == GHOSTTY_TARGET_SURFACE && target.target.surface) {
        void *view = ghostty_surface_userdata(target.target.surface);
        if (event.tag == GHOSTTY_ACTION_KEY_TABLE) {
            ghostty_action_key_table_s t = event.action.key_table;
            switch(t.tag) {
                case GHOSTTY_KEY_TABLE_ACTIVATE:
                    wb_keys(view,1,t.value.activate.name,t.value.activate.len);break;
                case GHOSTTY_KEY_TABLE_DEACTIVATE:wb_keys(view,2,NULL,0);break;
                case GHOSTTY_KEY_TABLE_DEACTIVATE_ALL:wb_keys(view,3,NULL,0);break;
            }
        } else {
            ghostty_action_key_sequence_s seq = event.action.key_sequence;
            if (seq.active) {
                NSString *label = wbTriggerLabel(seq.trigger);
                if(!label.length) label=@"…";
                wb_keys(view,4,label.UTF8String,[label lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
            } else wb_keys(view,5,NULL,0);
        }
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_INSPECTOR && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        bool visible=v.inspectorRequest ? v.inspectorRequest>0 : v.inspectorView!=nil;
        v.inspectorRequest=(event.action.inspector==GHOSTTY_INSPECTOR_TOGGLE?!visible:event.action.inspector==GHOSTTY_INSPECTOR_SHOW)?1:-1;
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_INITIAL_SIZE && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        v.initialSize=NSMakeSize(event.action.initial_size.width,event.action.initial_size.height);
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_CONFIG_CHANGE && target.tag==GHOSTTY_TARGET_APP){
        wbCaptureScheme(event.action.config_change.config);
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_RELOAD_CONFIG && event.action.reload_config.soft)return false;
    if(target.tag==GHOSTTY_TARGET_SURFACE && (event.tag==GHOSTTY_ACTION_UNDO ||
       event.tag==GHOSTTY_ACTION_REDO || event.tag==GHOSTTY_ACTION_NEW_WINDOW))
        return wb_enqueue_host_action(target,event);
    if(wbQueueAction(event.tag))return true;
    if(event.tag==GHOSTTY_ACTION_TOGGLE_VISIBILITY){dispatch_async(dispatch_get_main_queue(),^{wb_show_terminals();});return true;}
    // Zig already checked vt-window-resize-allowed and converted cells to points.
    if(event.tag==GHOSTTY_ACTION_RESIZE_WINDOW && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        if(!v.window || v.inspectorView)return false;
        if(v.window.tabGroup.windows.count>1){
#ifdef WB_FIXTURES
            if(testing)fprintf(stderr,"VT resize tabs_blocked=true\n");
#endif
            return false;
        }
        v.pendingResize=NSMakeSize(event.action.resize_window.width,event.action.resize_window.height);
        return true;
    }
    if(wb_enqueue_host_action(target,event))return true;
    if(event.tag==GHOSTTY_ACTION_CELL_SIZE && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        dispatch_async(dispatch_get_main_queue(),^{v.faceEpoch++;wbResizeSteps(v);});
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_PWD && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        const char *pwd=event.action.pwd.pwd;
        NSString *path=pwd?[NSString stringWithUTF8String:pwd]:nil;
        dispatch_async(dispatch_get_main_queue(),^{
            NSString *next=path.isAbsolutePath?path:nil;
            if(![v.reportedDirectory isEqual:next]){
                v.reportedDirectory=next;
                wbDirectoryProxy(v);
            }
        });
        return true;
    }
    if((event.tag==GHOSTTY_ACTION_SET_TITLE||event.tag==GHOSTTY_ACTION_SET_TAB_TITLE)&&target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        bool tab=event.tag==GHOSTTY_ACTION_SET_TAB_TITLE;
        const char *raw=tab?event.action.set_tab_title.title:event.action.set_title.title;
        NSString *value=raw?[NSString stringWithUTF8String:raw]:@"";
        dispatch_async(dispatch_get_main_queue(),^{
            if(tab)v.pendingTab=value;else v.pendingName=value;
        });
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_SECURE_INPUT)return wbSecureAction(target,event.action.secure_input);
    if(event.tag==GHOSTTY_ACTION_READONLY && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        v.locked=event.action.readonly==GHOSTTY_READONLY_ON;
        return true;
    }
    if((event.tag==GHOSTTY_ACTION_SEARCH_TOTAL||event.tag==GHOSTTY_ACTION_SEARCH_SELECTED) &&
       target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        bool total=event.tag==GHOSTTY_ACTION_SEARCH_TOTAL;
        NSInteger value=total?event.action.search_total.total:event.action.search_selected.selected;
        dispatch_async(dispatch_get_main_queue(),^{
            if(total)v.searchTotal=value;else v.searchSelected=value;
        });
        return true;
    }
    if(event.tag==GHOSTTY_ACTION_MOUSE_OVER_LINK && target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        ghostty_action_mouse_over_link_s link=event.action.mouse_over_link;
        wb_link_hover((__bridge void *)v,(const uint8_t *)link.url,link.len);
        v.hoverLink=link.len?[[NSString alloc] initWithBytes:link.url length:link.len encoding:NSUTF8StringEncoding]:nil;
        return true;
    }
    if(target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface){
        WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
        switch(event.tag){
            case GHOSTTY_ACTION_COLOR_CHANGE:{
                ghostty_action_color_change_s color=event.action.color_change;
                if(color.kind==GHOSTTY_ACTION_COLOR_KIND_BACKGROUND){
                    v.surfaceBackground=0x1000000|(color.r<<16)|(color.g<<8)|color.b;
                    wbPresentationBlock(^{[v.scrollOverlay updateKnobAppearance];});
                }
                return true;
            }
            case GHOSTTY_ACTION_EXPORT_TERMINAL_IO:return wbExportIO(v,event.action.export_terminal_io);
            case GHOSTTY_ACTION_RENDERER_HEALTH:v.unhealthy=event.action.renderer_health!=GHOSTTY_RENDERER_HEALTH_HEALTHY;return true;
            case GHOSTTY_ACTION_SHOW_CHILD_EXITED:return wbChildExited(v,event.action.child_exited);
            case GHOSTTY_ACTION_SELECTION_CHANGED:[v wbSelectionChanged];return true;
            case GHOSTTY_ACTION_END_SEARCH:v.searchEnded=YES;return true;
            case GHOSTTY_ACTION_RING_BELL:wbRing(v);return true;
            case GHOSTTY_ACTION_COMMAND_FINISHED:wbCommandFinished(v,event.action.command_finished);wbWakeWindow(v.window);return true;
            case GHOSTTY_ACTION_PRESENT_TERMINAL:if(!v.parked)v.presentRequested=WBPresentWithHighlight;return true;
            case GHOSTTY_ACTION_DESKTOP_NOTIFICATION:{
                ghostty_action_desktop_notification_s note=event.action.desktop_notification;
                if(wbDesktopEnabled && note.title && note.body)
                    wbDeliverNotice(v,[NSString stringWithUTF8String:note.title],[NSString stringWithUTF8String:note.body],YES);
                return true;
            }
            default:break;
        }
    }
    return false;
}


#include "terminal_clip.inc"
static void closed(void *u, bool alive) {
    WBTerminal *view = (__bridge WBTerminal *)u;
    if (!alive && (!view.surface || ghostty_surface_process_exited(view.surface))) {
        view.exited=YES;
        wbWakeWindow(view.window);
    } else wbQueueBinding(view,@"close_surface");
}
extern void wb_commands_reset(void);
extern void wb_command_entry(const char *,const char *,const char *,const char *,const char *);
static NSString *wbCommandKeys(ghostty_config_t config,const char *action){
    if(!action)return @"";
    return wbTriggerLabel(ghostty_config_trigger(config,action,strlen(action)));
}
static NSString *wbTriggerLabel(ghostty_input_trigger_s t){
    NSString *key=nil;
    if(t.tag==GHOSTTY_TRIGGER_UNICODE && t.key.unicode && t.key.unicode<=0x10ffff)
        key=[[NSString alloc] initWithBytes:&t.key.unicode length:4 encoding:NSUTF32LittleEndianStringEncoding];
    if(t.tag==GHOSTTY_TRIGGER_PHYSICAL){
        int k=t.key.physical;
        if(k>=GHOSTTY_KEY_A && k<=GHOSTTY_KEY_Z)key=[NSString stringWithFormat:@"%c",'A'+k-GHOSTTY_KEY_A];
        else if(k>=GHOSTTY_KEY_DIGIT_0 && k<=GHOSTTY_KEY_DIGIT_9)key=[NSString stringWithFormat:@"%c",'0'+k-GHOSTTY_KEY_DIGIT_0];
        else if(k>=GHOSTTY_KEY_F1 && k<=GHOSTTY_KEY_F20)key=[NSString stringWithFormat:@"F%d",1+k-GHOSTTY_KEY_F1];
        else switch(k){
            case GHOSTTY_KEY_SPACE:key=@"Space";break;
            case GHOSTTY_KEY_TAB:key=@"⇥";break;
            case GHOSTTY_KEY_ESCAPE:key=@"⎋";break;
            case GHOSTTY_KEY_BACKSPACE:key=@"⌫";break;
            case GHOSTTY_KEY_SLASH:key=@"/";break;
            case GHOSTTY_KEY_COMMA:key=@",";break;
            case GHOSTTY_KEY_PERIOD:key=@".";break;
            case GHOSTTY_KEY_MINUS:key=@"-";break;
            case GHOSTTY_KEY_EQUAL:key=@"=";break;
            case GHOSTTY_KEY_ENTER:key=@"↩";break;
            case GHOSTTY_KEY_PAGE_UP:key=@"⇞";break;
            case GHOSTTY_KEY_PAGE_DOWN:key=@"⇟";break;
            case GHOSTTY_KEY_HOME:key=@"↖";break;
            case GHOSTTY_KEY_END:key=@"↘";break;
            case GHOSTTY_KEY_ARROW_UP:key=@"↑";break;
            case GHOSTTY_KEY_ARROW_DOWN:key=@"↓";break;
            case GHOSTTY_KEY_ARROW_LEFT:key=@"←";break;
            case GHOSTTY_KEY_ARROW_RIGHT:key=@"→";break;
            default:break;
        }
    }
    if(!key.length)return @"";
    return [NSString stringWithFormat:@"%@%@%@%@%@",t.mods&GHOSTTY_MODS_CTRL?@"⌃":@"",
        t.mods&GHOSTTY_MODS_ALT?@"⌥":@"",t.mods&GHOSTTY_MODS_SHIFT?@"⇧":@"",
        t.mods&GHOSTTY_MODS_SUPER?@"⌘":@"",key.uppercaseString];
}
static NSString *wbTabShortcuts[9];
static uint8_t wbResizeMode,wbResizePosition;
static uint64_t wbResizeDuration;
static void wbReadResizeOverlay(ghostty_config_t config){
    const char *mode=NULL,*pos=NULL;
    ghostty_config_get(config,&mode,"resize-overlay",strlen("resize-overlay"));
    ghostty_config_get(config,&pos,"resize-overlay-position",strlen("resize-overlay-position"));
    wbResizeMode=mode && !strcmp(mode,"never")?0:mode && !strcmp(mode,"always")?2:1;
    const char *positions[]={"center","top-left","top-center","top-right","bottom-left","bottom-center","bottom-right"};
    wbResizePosition=0;
    for(uint8_t i=1;pos && i<7;i++)if(!strcmp(pos,positions[i]))wbResizePosition=i;
    wbResizeDuration=750;
    ghostty_config_get(config,&wbResizeDuration,"resize-overlay-duration",strlen("resize-overlay-duration"));
}
uint8_t wb_resize_overlay(void *ptr,double *times,uint64_t *duration){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface || !v.window || !v.firstGeometryAt || v.hiddenOrHasHiddenAncestor)return 0;
    times[0]=v.firstGeometryAt;times[1]=v.geometryAt;times[2]=v.focusedAt;
    times[3]=NSProcessInfo.processInfo.systemUptime;
    *duration=wbResizeDuration;
    return (wbResizeMode<<4)|wbResizePosition;
}
static uint64_t wbUndoTimeout;
uint64_t wb_undo_timeout(void){return wbUndoTimeout;}
static uint32_t wbSplitZoom;
bool wb_keep_zoom(void){return (wbSplitZoom&1)!=0;}
static void wbReadCommands(ghostty_config_t config){
    wbUndoTimeout=5000;
    ghostty_config_get(config,&wbUndoTimeout,"undo-timeout",strlen("undo-timeout"));
    wbSplitZoom=0;
    ghostty_config_get(config,&wbSplitZoom,"split-preserve-zoom",strlen("split-preserve-zoom"));
    wbReadNotifications(config);
    wbReadResizeOverlay(config);
    wbReadSplitColors(config);
    const char *handle=NULL;
    ghostty_config_get(config,&handle,"drag-handle",strlen("drag-handle"));
    wbHandleMode=handle && !strcmp(handle,"never")?0:handle && !strcmp(handle,"always")?2:1;
    ghostty_config_get(config,&wbExitThreshold,"abnormal-command-exit-runtime",strlen("abnormal-command-exit-runtime"));
    wbReadScrollbar(config);
    wbProgressEnabled=true;
    ghostty_config_get(config,&wbProgressEnabled,"progress-style",strlen("progress-style"));
    wbFollowMouse=false;
    ghostty_config_get(config,&wbFollowMouse,"focus-follows-mouse",strlen("focus-follows-mouse"));
    for(int n=1;n<=9;n++){
        NSString *key=wbCommandKeys(config,[[NSString stringWithFormat:@"goto_tab:%d",n] UTF8String]);
        wbTabShortcuts[n-1]=key.length?[key stringByAppendingString:@" "]:@"";
    }
    ghostty_config_command_list_s entries={0};
    static const char key[]="command-palette-entry";
    wb_commands_reset();
    if(!ghostty_config_get(config,&entries,key,sizeof(key)-1))return;
    for(size_t i=0;i<entries.len;i++){
        ghostty_command_s c=entries.commands[i];
        wb_command_entry(c.action_key,c.action,c.title,c.description,wbCommandKeys(config,c.action).UTF8String);
    }
}
static void wbDocumentKeysStart(void);
static void wbDocumentKeysStop(void);
#ifdef WB_FIXTURES
#import <CoreText/CoreText.h>
static bool wbCopyProbe(void);
#endif
bool wb_start(const char *path,bool fixture) {
#ifdef WB_FIXTURES
    testing=fixture;
    if(testing && getenv("WB_RUNTIME_TEST")){
        NSString *base=@(getenv("WB_RUNTIME_TEST"));
        for(NSString *name in @[@"normal.ttf",@"italic.ttf"]){
            NSURL *url=[NSURL fileURLWithPath:[base stringByAppendingPathComponent:name]];
            if([NSFileManager.defaultManager fileExistsAtPath:url.path] &&
                !CTFontManagerRegisterFontsForURL((__bridge CFURLRef)url,kCTFontManagerScopeProcess,NULL))return false;
        }
    }
    // Automated windows are often occluded by the test runner. Keep their
    // event timers live without preventing display or system sleep.
    if(testing)wbTestActivity=[NSProcessInfo.processInfo
        beginActivityWithOptions:NSActivityUserInitiatedAllowingIdleSystemSleep
        reason:@"Run isolated window regression"];
#else
    if(fixture)return false;
#endif
    // Prefer terminal key repeat over the macOS press-and-hold accents menu.
    // Keep the explicit full-screen command and avoid automatic text
    // heuristics in terminal views. Registration only affects this process.
    [NSUserDefaults.standardUserDefaults registerDefaults:@{
        @"ApplePressAndHoldEnabled":@NO,
        @"NSAutoFillHeuristicControllerEnabled":@NO
    }];
    static char name[]="workbench";
    static char *args[]={name,NULL};
    if (engine || (!wbHasCommandLine && ghostty_init(1,args)!=GHOSTTY_SUCCESS)) return false;
    ghostty_config_t cfg=ghostty_config_new();
    if (!cfg) return false;
    ghostty_config_load_file(cfg,path);
#ifdef WB_FIXTURES
    if(testing && getenv("WB_RUNTIME_TEST")){
        NSString *extra=[@(getenv("WB_RUNTIME_TEST")) stringByAppendingPathComponent:@"start.conf"];
        if([NSFileManager.defaultManager fileExistsAtPath:extra])
            ghostty_config_load_file(cfg,extra.fileSystemRepresentation);
    }
#endif
    if(wbHasCommandLine){
        ghostty_config_load_cli_args(cfg);
        ghostty_config_load_recursive_files(cfg);
    }
    wbBaseConfig=ghostty_config_clone(cfg);
    ghostty_config_finalize(cfg);
    wbSyncTheme(cfg);
    wbReadCommands(cfg);
    wbSecureConfig(cfg);
    ghostty_config_get(cfg,&editorPalette,"palette",7);
    ghostty_runtime_config_s runtime={
        .supports_selection_clipboard=true,.wakeup_cb=wake,.action_cb=action,.read_clipboard_cb=readClip,
        .confirm_read_clipboard_cb=confirmClip,.write_clipboard_cb=writeClip,
        .close_surface_cb=closed
    };
    engine=ghostty_app_new(&runtime,cfg);
    if(engine){
        wbSchemeStart();
        wbSetCoreScheme();
        cfg=wbResolveScheme(cfg);
        wbConfigureBindings(cfg);
        wbDockIcon(cfg);
    }else ghostty_config_free(cfg);
    if(engine){wbSecureStart();wbDocumentKeysStart();wbStartNotices();}
    return engine != NULL;
}
// Snapshot the original responder before GPUI and AppKit process a press.
// Only a WBTerminal that actually receives this same event consumes it.
static id wbTerminalPressMonitor;
static __weak NSEvent *wbTerminalPress;
static __weak NSResponder *wbTerminalResponder;
static BOOL wbTerminalWasActive;
static void wbWatchDisplay(NSWindow *window);
// Track attached views weakly. A modifier release must also reach the other
// splits after focus moved, so their cursor and link highlight can reset.
// AppKit itself sends the event to the first responder. Never relay text,
// keyDown or keyUp, including while the user is editing a document or sheet.
static NSHashTable<WBTerminal *> *wbTerminalViews;
static void wbRelayFlags(NSEvent *event){
    if(event.type!=NSEventTypeFlagsChanged)return;
    NSWindow *w=event.window?:NSApp.keyWindow;
    if(!w || w.attachedSheet || w.sheetParent)return;
    NSResponder *responder=w.firstResponder;
    for(WBTerminal *pane in wbTerminalViews.allObjects){
        if(pane==responder || pane.window!=w || pane.parked || pane.paneHidden ||
           pane.hiddenOrHasHiddenAncestor || !pane.surface)continue;
        [pane flagsChanged:event];
    }
}
#ifdef WB_FIXTURES
bool wb_fixture_modifiers(void *focus,void *a,void *b,bool zoomed){
    WBTerminal *target=(__bridge WBTerminal *)focus,*left=(__bridge WBTerminal *)a,*right=(__bridge WBTerminal *)b;
    if(!testing || !getenv("WB_SPLIT_TEST") || !target.surface || !left.surface || !right.surface ||
       !target.window || target.window.firstResponder!=target || target.paneHidden || target.hasMarkedText)return false;
    NSArray<WBTerminal *> *panes=@[target,left,right];
    NSUInteger before[]={target.modifierCount,left.modifierCount,right.modifierCount};
    for(int i=0;i<2;i++){
        NSEvent *event=[NSEvent keyEventWithType:NSEventTypeFlagsChanged location:NSZeroPoint
            modifierFlags:i?0:NSEventModifierFlagShift timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:target.window.windowNumber context:nil characters:@"" charactersIgnoringModifiers:@""
            isARepeat:NO keyCode:0x38];
        if(!event || event.window!=target.window)return false;
        wbRelayFlags(event);
        [target flagsChanged:event];
    }
    BOOL matched=YES;
    for(NSUInteger i=0;i<3;i++){
        NSUInteger expected=i && zoomed?0:2;
        if(panes[i].modifierCount-before[i]!=expected)matched=NO;
    }
    fprintf(stderr,"Split modifier zoom=%d counts=%lu,%lu,%lu valid=%d\n",zoomed,
        (unsigned long)(target.modifierCount-before[0]),(unsigned long)(left.modifierCount-before[1]),
        (unsigned long)(right.modifierCount-before[2]),matched);
    return matched;
}
#endif
static void wbStartPressMonitor(void){
    if(wbTerminalPressMonitor)return;
    wbTerminalViews=[NSHashTable weakObjectsHashTable];
    wbTerminalPressMonitor=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown|NSEventMaskFlagsChanged handler:^NSEvent *(NSEvent *event){
        if(event.type==NSEventTypeFlagsChanged){
            wbRelayFlags(event);
            return event;
        }
        wbTerminalPress=event;
        wbTerminalResponder=event.window.firstResponder;
        wbTerminalWasActive=NSApp.active && event.window.keyWindow;
        return event;
    }];
}
static void wbStopServices(void);
void wb_stop(void) {
#ifdef WB_FIXTURES
    if(wbTestActivity){
        [NSProcessInfo.processInfo endActivity:wbTestActivity];
        wbTestActivity=nil;
    }
#endif
    if(wbTerminalPressMonitor)[NSEvent removeMonitor:wbTerminalPressMonitor];
    wbTerminalPressMonitor=nil;
    wbTerminalViews=nil;
    wbTerminalPress=nil;
    wbTerminalResponder=nil;
    wbDocumentKeysStop();
    wbStopNotices();
    wbStopServices();
    wbStopBindings();
    wbSecureStop();
    ghostty_app_t app=engine;
    engine=NULL;
    wbSchemeStop();
    if(app) ghostty_app_free(app);
    ghostty_config_free(wbBaseConfig);wbBaseConfig=NULL;
    if(testing) fprintf(stderr,"M0 created=%u released=%u remaining=%u\n",created,released,created-released);
}
bool wb_busy(void) { return engine && ghostty_app_needs_confirm_quit(engine); }

#include "terminal_keyboard.inc"
static NSString *plain(id text) {
    return [text isKindOfClass:NSAttributedString.class] ? [text string] : text;
}
#ifdef WB_FIXTURES
static void restoreInput(WBTerminal *v);
#endif
#include "inspector.inc"
@implementation WBTerminal
#include "accessibility_focus.inc"
#include "terminal_accessibility.inc"
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)becomeFirstResponder {
    if(![super becomeFirstResponder])return NO;
    _focusedAt=NSProcessInfo.processInfo.systemUptime;
    dispatch_async(dispatch_get_main_queue(),^{wbDirectoryProxy(self);wbResizeSteps(self);wbRefreshShield();});
    wbClearNotifications(self);
    if (_surface) ghostty_surface_set_focus(_surface,true);
    if(self.window.isKeyWindow)wb_reconcile_input(NSApp.active,wbAutoSecure && self.passwordInput && _surface);
    return YES;
}
- (BOOL)resignFirstResponder {
    // Let AppKit finish the originating input method's composition. Discarding
    // the marked text here loses pinyin when a keyboard shortcut changes tabs.
    if(![super resignFirstResponder])return NO;
    _tuiSelection=NO;
    if(wbShield.superview==self)wbShowShield(nil);
    if(self.window.firstResponder==self)self.window.representedURL=nil;
    _leadSurrogate=0;
    _pendingCommandTime=0;
    [_commandPresses removeAllIndexes];
    [_hostActions removeAllObjects];
    if (_surface) ghostty_surface_set_focus(_surface,false);
    if(self.window.isKeyWindow)wb_reconcile_input(NSApp.active,false);
    return YES;
}
- (void)syncSize {
    if (!_surface || !self.window || NSIsEmptyRect(self.bounds)) return;
    if(!NSEqualSizes(_lastGeometry,self.bounds.size)){
        _tuiSelection=NO;
        ghostty_action_scrollbar_s before=self.scrollState;
        _findResizeRows=(_lastGeometry.width<=self.bounds.size.width &&
            _lastGeometry.height>self.bounds.size.height && before.len==before.total &&
            _searchTotal>0 && !_searchEnded && !_passwordInput)?before.len:0;
#ifdef WB_FIXTURES
        if(testing && getenv("WB_SERVICE_SPLITS") && _searchTotal>0)
            fprintf(stderr,"Find resize %.0fx%.0f -> %.0fx%.0f rows=%llu total=%llu protected=%d\n",
                _lastGeometry.width,_lastGeometry.height,self.bounds.size.width,self.bounds.size.height,
                (unsigned long long)before.len,(unsigned long long)before.total,_findResizeRows>0);
#endif
        _lastGeometry=self.bounds.size;
        _geometryAt=NSProcessInfo.processInfo.systemUptime;
        if(!_firstGeometryAt)_firstGeometryAt=_geometryAt;
    }
    double scale=self.window.backingScaleFactor;
    NSSize size=[self convertSizeToBacking:self.bounds.size];
    ghostty_surface_set_content_scale(_surface,scale,scale);
    ghostty_surface_set_size(_surface,round(size.width),round(size.height));
    ghostty_surface_set_display_id(_surface,[self.window.screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue]);
    if(self.hasMarkedText) [self.inputContext invalidateCharacterCoordinates];
}
- (void)setFrameSize:(NSSize)size { [super setFrameSize:size]; [self syncSize]; }
- (void)viewDidChangeBackingProperties { [super viewDidChangeBackingProperties]; self.faceEpoch++; [self syncSize]; wbResizeSteps(self); }
- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    self.dropProcess=0;
    if(testing && self.window)self.fixtureWindow=self.window;
    wbWatchDisplay(self.window);
    if(self.window)[wbTerminalViews addObject:self];
    else [wbTerminalViews removeObject:self];
    // Match native controls and the system title bar to the workspace palette.
    if (self.window && !self.window.appearance)
        self.window.appearance=wbWindowStyle();
    NSNotificationCenter *nc=NSNotificationCenter.defaultCenter;
    [nc removeObserver:self name:NSWindowDidBecomeKeyNotification object:nil];
    if(self.window)[nc addObserver:self selector:@selector(wbBecameKey:) name:NSWindowDidBecomeKeyNotification object:self.window];
    [nc removeObserver:self name:NSWindowDidChangeScreenNotification object:nil];
    if(self.window) [nc addObserver:self selector:@selector(screenChanged:) name:NSWindowDidChangeScreenNotification object:self.window];
    [nc removeObserver:self name:NSWindowDidChangeOcclusionStateNotification object:nil];
    if(self.window)[nc addObserver:self selector:@selector(visibilityChanged:) name:NSWindowDidChangeOcclusionStateNotification object:self.window];
    [self syncSize];
    [self syncVisibility];
    if(self.window && self.scrollState.total)wbUpdateScrollbar(self);
}
- (void)wbBecameKey:(NSNotification *)note { if(wbFocused(self))wbClearNotifications(self); }
- (void)screenChanged:(NSNotification *)note { [self syncSize]; }
- (void)syncVisibility {
    if(!_surface)return;
    BOOL visible=!self.paneHidden && !self.hiddenOrHasHiddenAncestor &&
        (self.window.occlusionState&NSWindowOcclusionStateVisible)!=0;
#ifdef WB_FIXTURES
    // Pixel checks need real Zig frames when the test window is occluded.
    // Never change key-window state or render a hidden tab. Normal bulk
    // and foreground runs use AppKit.
    if(self.offscreenScroll && self.window && !self.paneHidden && !self.hiddenOrHasHiddenAncestor)
        visible=YES;
#endif
    ghostty_surface_set_occlusion(_surface,visible);
}
- (void)visibilityChanged:(NSNotification *)note { [self syncVisibility]; }
- (void)viewDidHide {
    [super viewDidHide];
    if(wbShield.superview==self)wbShowShield(nil);
    if(_surface)ghostty_surface_set_occlusion(_surface,false);
}
- (void)viewDidUnhide {
    [super viewDidUnhide];
    wbRefreshShield();
    if(_surface) { [self syncSize]; [self syncVisibility]; ghostty_surface_refresh(_surface); }
}
- (void)shutdown {
    if (!_surface) return;
    wbForgetOverviewFrame(self);
    [wbTerminalViews removeObject:self];
    [self unregisterDraggedTypes];
    self.dropProcess=0;
#ifdef WB_FIXTURES
    restoreInput(self);
#endif
    if(self.clip)wb_clip_finish((__bridge void*)self,self.clip.token,false,false);
    wbClearNotifications(self);
    _axContent=nil;
    _axProgress=nil;
    wbInspectorStop(self);
    ghostty_surface_t surface=_surface;
    if(testing) fprintf(stderr,"M0 pid=%llu\n",(unsigned long long)ghostty_surface_foreground_pid(surface));
    _surface=NULL;
    wbSecureRefresh();
    ghostty_surface_free(surface);
    wb_progress((__bridge void *)self,0,-1);
    wb_keys((__bridge void *)self,0,NULL,0);
    wb_link_hover((__bridge void *)self,NULL,0);
    ++released;
}
- (BOOL)sendTerminalKey:(ghostty_input_key_s)key {
    if(!_surface)return NO;
    if(_servicePane && (_exited || ghostty_surface_process_exited(_surface))){
        ghostty_binding_flags_e flags=0;
        if(!ghostty_surface_key_is_binding(_surface,key,&flags) ||
           !(flags&GHOSTTY_BINDING_FLAGS_CONSUMED) || (flags&GHOSTTY_BINDING_FLAGS_PERFORMABLE))return NO;
    }
    return ghostty_surface_key(_surface,key);
}
- (void)recordCommandPress:(NSEvent *)event {
    if(!(event.modifierFlags & NSEventModifierFlagCommand))return;
    if(!_commandPresses)_commandPresses=[NSMutableIndexSet indexSet];
    [_commandPresses addIndex:event.keyCode];
}
- (void)keyDown:(NSEvent *)e {
    _tuiSelection=NO;
    _findResizeRows=0;
    _pendingCommandTime=0;
    if(!_surface)return;
    if(_servicePane && (_exited || ghostty_surface_process_exited(_surface))){
        ghostty_input_key_s key=wbTerminalKeyEvent(e,e,e.isARepeat?GHOSTTY_ACTION_REPEAT:GHOSTTY_ACTION_PRESS);
        NSString *text=wbEventText(e);
        key.text=text.UTF8String;
        [self sendTerminalKey:key];
        return;
    }
    wbClearBell(self);
    [self recordCommandPress:e];
    NSEvent *translation=wbTranslationEvent(e,ghostty_surface_key_translation_mods(_surface,mods(e)));
    BOOL wasMarked=self.hasMarkedText;
    NSString *before=wasMarked?nil:wbInputSourceID();
    NSMutableArray<NSString *> *commits=[NSMutableArray array];
    NSMutableArray *previous=_keyCommits;
    _keyCommits=commits;
#ifdef WB_FIXTURES
    if(testing && _testCommit){
        // Replay NSTextInputClient callbacks locally. No system keyboard
        // source is selected and no key is sent to an actual input method.
        if(_testCommit.length)[self insertText:_testCommit replacementRange:NSMakeRange(NSNotFound,0)];
        else if(e.keyCode==kVK_Escape)[self unmarkText];
    }else
#endif
    [self interpretKeyEvents:@[translation]];
    _keyCommits=previous;
    if(!_surface)return;
    if(self.imeTest && (e.keyCode==24 || e.keyCode==27 || e.keyCode==53 || e.keyCode==36)){
        fprintf(stderr,"IME control=%d before=%d after=%d commits=%u\n",e.keyCode,wasMarked,self.hasMarkedText,self.commits);
    }
    if(!wasMarked){
        NSString *after=wbInputSourceID();
        if(before!=after && ![before isEqualToString:after])return;
    }
    if(self.hasMarkedText)
        ghostty_surface_preedit(_surface,_marked.UTF8String,[_marked lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
    else if(wasMarked) ghostty_surface_preedit(_surface,NULL,0);
    wbSendTranslated(e,translation,wasMarked,self.hasMarkedText,commits,^(ghostty_input_key_s key){
        [self sendTerminalKey:key];
    });
    if(_hostActions.count)wbWakeTerminalFind(self);
}
- (void)keyUp:(NSEvent *)e {
    if(e.keyCode==_pendingCommandCode)_pendingCommandTime=0;
    [_commandPresses removeIndex:e.keyCode];
    if(_surface)[self sendTerminalKey:wbTerminalKeyEvent(e,e,GHOSTTY_ACTION_RELEASE)];
}
- (void)flagsChanged:(NSEvent *)event {
    ghostty_input_action_e action;
    if(!_surface || self.hasMarkedText || !wbModifierAction(event.keyCode,event.modifierFlags,&action))return;
#ifdef WB_FIXTURES
    if(testing)self.modifierCount++;
#endif
    [self sendTerminalKey:wbTerminalKeyEvent(event,event,action)];
}
- (void)copy:(id)sender {
    ghostty_text_s sel={0};
    if(_surface && ghostty_surface_read_selection(_surface,&sel)) {
        ghostty_clipboard_content_s item={"text/plain",sel.text,sel.text_len};
        writeClip(NULL,GHOSTTY_CLIPBOARD_STANDARD,&item,1,false);
        ghostty_surface_free_text(_surface,&sel);
    }
}
- (void)paste:(id)sender {
    if(testing||self.locked)return;
    NSString *s=wbPasteText(filePasteboard(),NO);
    if(_surface && s.length) ghostty_surface_paste_text(_surface,s.UTF8String,[s lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
}
- (void)selectAll:(id)sender {
    if(_surface) ghostty_surface_binding_action(_surface,"select_all",10);
}
- (BOOL)terminalEquivalent:(NSEvent *)e {
    if(!_surface || e.type!=NSEventTypeKeyDown)return NO;
    ghostty_input_key_s key=wbTerminalKeyEvent(e,e,e.isARepeat?GHOSTTY_ACTION_REPEAT:GHOSTTY_ACTION_PRESS);
    // A performable binding (Shift+arrow without a selection) can fall
    // through to the PTY. Filter AppKit function-key scalars just as in
    // keyDown: so Ghostty retains Shift and encodes the physical key.
    NSString *text=wbEventText(e);
    key.text=text.UTF8String;
    if(!ghostty_surface_key_is_binding(_surface,key,NULL))return NO;
    // AppKit may consume a Control sequence leader (e.g. Control-X)
    // to finish a composition. Do not start a Ghostty sequence before
    // interpretKeyEvents: has delivered the input method's decision.
    if(self.hasMarkedText && (key.mods & GHOSTTY_MODS_CTRL) && !(key.mods & GHOSTTY_MODS_SUPER)){
        [self keyDown:e];
        return YES;
    }
    if(![self sendTerminalKey:key])return NO;
    [self recordCommandPress:e];
    if(_hostActions.count)wbWakeTerminalFind(self);
    return YES;
}
- (BOOL)matchesPendingCommand:(NSEvent *)e {
    return _pendingCommandTime!=0 && e.type==NSEventTypeKeyDown &&
        e.timestamp==_pendingCommandTime && e.keyCode==_pendingCommandCode &&
        e.modifierFlags==_pendingCommandFlags && (!e.window || e.window==self.window);
}
- (BOOL)performKeyEquivalent:(NSEvent *)e {
    if(self.window.firstResponder!=self || e.type!=NSEventTypeKeyDown || !_surface)return NO;
    BOOL returning=[self matchesPendingCommand:e];
    // AppKit may check a synthetic Escape while resolving Command-Period.
    // That event has no timestamp and must not displace the real command.
    if(e.timestamp)_pendingCommandTime=0;
    ghostty_input_mods_e flags=mods(e);
    // Option and function keys may also have explicit surface bindings.
    // Keep text composition and its candidate navigation with AppKit.
    if(!(flags & (GHOSTTY_MODS_SUPER|GHOSTTY_MODS_CTRL)) &&
       (self.hasMarkedText || _leadSurrogate ||
        !(e.modifierFlags & (NSEventModifierFlagOption|NSEventModifierFlagFunction))))return NO;
    if([self terminalEquivalent:e])return YES;
    // AppKit reserves these control combinations before keyDown:.
    NSString *equivalent=nil;
    if([e.charactersIgnoringModifiers isEqual:@"\r"]){
        if(!(flags&GHOSTTY_MODS_CTRL))return NO;
        equivalent=@"\r";
    }else if([e.charactersIgnoringModifiers isEqual:@"/"]){
        if(!(flags&GHOSTTY_MODS_CTRL) ||
           (flags & (GHOSTTY_MODS_SHIFT|GHOSTTY_MODS_SUPER|GHOSTTY_MODS_ALT)))return NO;
        equivalent=@"_";
    }else{
        // Give system shortcuts the first pass. A synthetic Escape generated
        // by cancel: has timestamp zero and must never become terminal input.
        if(!e.timestamp || !(flags&(GHOSTTY_MODS_SUPER|GHOSTTY_MODS_CTRL)) ||
           self.hasMarkedText || _leadSurrogate)return NO;
        if(!returning){
            _pendingCommandTime=e.timestamp;
            _pendingCommandCode=e.keyCode;
            _pendingCommandFlags=e.modifierFlags;
            return NO;
        }
        equivalent=e.characters ?: @"";
    }
    NSEvent *event=[NSEvent keyEventWithType:e.type location:e.locationInWindow modifierFlags:e.modifierFlags
        timestamp:e.timestamp windowNumber:e.windowNumber context:nil characters:equivalent
        charactersIgnoringModifiers:equivalent isARepeat:e.isARepeat keyCode:e.keyCode];
    if(!event)return NO;
    [self keyDown:event];
    return YES;
}
- (void)insertText:(id)value replacementRange:(NSRange)range {
    if(!_surface || !([value isKindOfClass:NSString.class] || [value isKindOfClass:NSAttributedString.class]))return;
    NSString *s=plain(value);
    // AppKit can split one non-BMP scalar across two insertText calls.
    unichar lead=_leadSurrogate;
    [self unmarkText];
    // An explicit empty insertion cancels preedit. Record that the IME
    // handled the key so it cannot fall back to the physical key's text.
    if(!s.length){
        [_keyCommits addObject:@""];
        return;
    }
    if(s.length==1) {
        unichar unit=[s characterAtIndex:0];
        if(CFStringIsSurrogateHighCharacter(unit)){
            _leadSurrogate=unit;
            [_keyCommits addObject:@""];
            return;
        }
        if(CFStringIsSurrogateLowCharacter(unit)){
            if(!lead){[_keyCommits addObject:@""];return;}
            unichar pair[]={lead,unit};
            s=[NSString stringWithCharacters:pair length:2];
        }
    }
    if(!s.UTF8String)return;
    if(self.imeTest && !wbControlText(s))self.commits++;
    if(_keyCommits){
        [_keyCommits addObject:[s copy]];
        return;
    }
    [self sendTerminalKey:(ghostty_input_key_s){.action=GHOSTTY_ACTION_PRESS,.text=s.UTF8String}];
}
- (void)setMarkedText:(id)value selectedRange:(NSRange)selection replacementRange:(NSRange)range {
    if(self.imeTest) self.marks++;
    _leadSurrogate=0;
    self.marked=plain(value);
    selection.location=MIN(selection.location,_marked.length);
    selection.length=MIN(selection.length,_marked.length-selection.location);
    _selection=selection;
    if(_surface && !_keyCommits)ghostty_surface_preedit(_surface,_marked.UTF8String,[_marked lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
}
- (void)unmarkText {
    _leadSurrogate=0;
    if (_marked && _surface) ghostty_surface_preedit(_surface,NULL,0);
    _marked=nil;
}
- (BOOL)hasMarkedText { return _marked.length>0; }
- (NSRange)markedRange { return NSMakeRange(self.hasMarkedText?0:NSNotFound,_marked.length); }
- (NSRange)selectedRange {
    if(self.hasMarkedText)return _selection;
    ghostty_text_s text={0};
    if(!_surface || !ghostty_surface_read_selection(_surface,&text))return NSMakeRange(0,0);
    NSRange range=NSMakeRange(text.offset_start,text.offset_len);
    ghostty_surface_free_text(_surface,&text);
    return range;
}
- (NSArray *)validAttributesForMarkedText { return @[]; }
- (NSUInteger)characterIndexForPoint:(NSPoint)p { return NSNotFound; }
- (NSAttributedString *)attributedSubstringForProposedRange:(NSRange)r actualRange:(NSRangePointer)actual {
    if(!_surface || !r.length)return nil;
    ghostty_text_s text={0};
    if(!ghostty_surface_read_selection(_surface,&text))return nil;
    NSString *selected=[[NSString alloc] initWithBytes:text.text length:text.text_len encoding:NSUTF8StringEncoding];
    if(actual)*actual=NSMakeRange(text.offset_start,text.offset_len);
    ghostty_surface_free_text(_surface,&text);
    if(!selected.length)return nil;
    id font=CFBridgingRelease(ghostty_surface_quicklook_font(_surface));
    return [[NSAttributedString alloc] initWithString:selected attributes:font?@{NSFontAttributeName:font}:nil];
}
- (BOOL)replayCommandEvent:(NSEvent *)event {
    // Only replay inside the originating terminal. keyDown: clears the
    // pending timestamp before interpretKeyEvents: can invoke us recursively.
    if(![self matchesPendingCommand:event] || self.window.attachedSheet ||
       NSApp.modalWindow || self.window.firstResponder!=self)return NO;
    return [self performKeyEquivalent:event];
}
- (void)doCommandBySelector:(SEL)selector {
    [self replayCommandEvent:NSApp.currentEvent];
}
- (NSRect)firstRectForCharacterRange:(NSRange)r actualRange:(NSRangePointer)actual {
    double x=0,y=0,w=0,h=0;
    if(!_surface || !self.window)return NSZeroRect;
    ghostty_surface_size_s size=ghostty_surface_size(_surface);
    CGFloat scale=MAX(1,self.window.backingScaleFactor);
    ghostty_text_s selection={0};
    if(r.length && !self.hasMarkedText && !NSEqualRanges(r,self.selectedRange)
        && ghostty_surface_read_selection(_surface,&selection)){
        x=selection.tl_px_x-2;
        y=selection.tl_px_y+2;
        w=size.cell_width_px/scale;
        ghostty_surface_free_text(_surface,&selection);
    }else{
        ghostty_surface_ime_point(_surface,&x,&y,&w,&h);
    }
    if(!r.length && w>0){
        w=0;
        if(r.location!=NSNotFound && r.location<=_marked.length)x+=size.cell_width_px/scale*r.location;
    }
    if(actual) *actual=r;
    NSRect rect=NSMakeRect(x,self.bounds.size.height-y,w,MAX(size.cell_height_px/scale,h));
    NSRect screen=[self.window convertRectToScreen:[self convertRect:rect toView:nil]];
    if(self.imeTest && self.hasMarkedText){
        self.rects++;
        if(!NSIntersectsRect(NSInsetRect(screen,-0.5,0),[self.window convertRectToScreen:[self convertRect:self.bounds toView:nil]])){
            self.invalidRects++;
#ifdef WB_FIXTURES
            fprintf(stderr,"IME outside range=%lu,%lu x=%.2f y=%.2f w=%.2f h=%.2f bounds=%.2fx%.2f cells=%ux%u scale=%.1f\n",
                (unsigned long)r.location,(unsigned long)r.length,rect.origin.x,rect.origin.y,
                NSWidth(rect),NSHeight(rect),NSWidth(self.bounds),NSHeight(self.bounds),
                (unsigned)size.cell_width_px,(unsigned)size.cell_height_px,scale);
#endif
        }
    }
    return screen;
}
#include "terminal_mouse.inc"
@end

// Copy the snapshot before the parent can close or another tab gains focus.
float wb_inherit_shell(void *ptr,ghostty_surface_context_e context,void *out,void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface)return 0;
    ghostty_surface_config_s cfg=ghostty_surface_inherited_config(v.surface,context);
    if(cfg.working_directory){
        // embedded.zig newSurfaceOptions returns a caller-owned dupeSentinel.
        size_t len=strlen(cfg.working_directory);
        receive(out,(const uint8_t *)cfg.working_directory,len);
        ghostty_string_free((ghostty_string_s){.ptr=cfg.working_directory,.len=len,.sentinel=true});
    }
    return cfg.font_size;
}
static void wbRememberStart(void *ptr,const uint8_t *bytes,size_t length){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSString *path=[[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
    if(path.isAbsolutePath && [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location==NSNotFound)
        v.startingDirectory=path;
}
static NSString *wbLaunchDirectory(NSString *known,bool inherited){
    if(known || !inherited)return known;
    // working-directory=inherit leaves the child's chdir unset. Read the
    // process directory, never PWD, solely as a metadata fallback.
    NSString *path=NSFileManager.defaultManager.currentDirectoryPath;
    return path.isAbsolutePath && [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location==NSNotFound?path:nil;
}
#ifdef WB_FIXTURES
bool wb_fixture_launch_cwd(bool inherited,const char *known,const char *expected){
    @autoreleasepool{
        NSString *actual=wbLaunchDirectory(known?[NSString stringWithUTF8String:known]:nil,inherited);
        return expected?[actual isEqual:[NSString stringWithUTF8String:expected]]:actual==nil;
    }
}
#endif

static bool wbApplyConfiguration(void *,ghostty_surface_config_s *);
static const ghostty_env_var_s wbQuickFlag={.key="GHOSTTY_QUICK_TERMINAL",.value="1"};
// Script environment arrays are heap-owned by the caller. Override the
// script's value, including any duplicates, without modifying other keys.
static bool wbQuickScriptEnvironment(ghostty_surface_config_s *cfg){
    if(cfg->env_var_count>=SIZE_MAX/sizeof(ghostty_env_var_s))return false;
    bool found=false;
    for(size_t i=0;i<cfg->env_var_count;i++){
        if(strcmp(cfg->env_vars[i].key,wbQuickFlag.key))continue;
        cfg->env_vars[i]=wbQuickFlag;
        found=true;
    }
    if(found)return true;
    ghostty_env_var_s *entries=realloc(cfg->env_vars,(cfg->env_var_count+1)*sizeof(*entries));
    if(!entries)return false;
    cfg->env_vars=entries;
    entries[cfg->env_var_count++]=wbQuickFlag;
    return true;
}
#ifdef WB_FIXTURES
bool wb_fixture_quick_environment(void){
    const ghostty_env_var_s input[]={
        {.key="UNCHANGED",.value="保留"},
        {.key="GHOSTTY_QUICK_TERMINAL",.value="0"},
        {.key="GHOSTTY_QUICK_TERMINAL",.value="conflict"}
    };
    for(size_t n=0;n<=3;n++){
        ghostty_surface_config_s cfg={.env_var_count=n};
        if(n){
            cfg.env_vars=malloc(n*sizeof(*input));
            if(!cfg.env_vars)return false;
            memcpy(cfg.env_vars,input,n*sizeof(*input));
        }
        bool valid=wbQuickScriptEnvironment(&cfg) && cfg.env_var_count==(n<2?n+1:n);
        for(size_t i=0;valid && i<cfg.env_var_count;i++){
            ghostty_env_var_s expected=n && !i?input[0]:wbQuickFlag;
            valid=!strcmp(cfg.env_vars[i].key,expected.key) && !strcmp(cfg.env_vars[i].value,expected.value);
        }
        free(cfg.env_vars);
        if(!valid)return false;
    }
    ghostty_surface_config_s invalid={.env_var_count=SIZE_MAX};
    return !wbQuickScriptEnvironment(&invalid);
}
#endif
// The returned retained object is released by wb_release after detaching it.
#ifdef WB_FIXTURES
static BOOL wbFailNextTerminal;
bool wb_fixture_fail_next_terminal(void){
    if(!testing || !getenv("WB_KEY_BADGE") || wbFailNextTerminal)return false;
    wbFailNextTerminal=YES;
    return true;
}
#endif
static void *wbMakeTerminal(const char *directory, bool smoke, unsigned fixture,const char *cli,const char *command,const char *initial,void *request,ghostty_surface_context_e context,float fontSize,bool quick) {
#ifdef WB_FIXTURES
    if(testing && smoke && wbFailNextTerminal){wbFailNextTerminal=NO;return NULL;}
#endif
    WBTerminal *v=[[WBTerminal alloc] initWithFrame:NSMakeRect(0,0,720,280)];
    ghostty_surface_config_s cfg=ghostty_surface_config_new();
    cfg.platform_tag=GHOSTTY_PLATFORM_MACOS;
    cfg.platform.macos.nsview=(__bridge void *)v;
    cfg.userdata=(__bridge void *)v;
    cfg.scale_factor=NSScreen.mainScreen.backingScaleFactor;
    cfg.context=context;
    cfg.font_size=fontSize;
    cfg.working_directory=directory;
    // An empty cli marks the interactive project shell. Keep its normal
    // startup settings. Commands supplied later by AppleScript are separate.
    cfg.managed_command=command && (!cli || *cli) && !request;
    v.startingDirectory=directory?[NSString stringWithUTF8String:directory]:nil;
    if(initial){cfg.initial_input=initial;cfg.wait_after_command=true;}
    // In smoke mode no interactive shell receives test input.
#ifdef WB_FIXTURES
    ghostty_env_var_s peer={.key="WB_KITTY_EXE",.value=NSBundle.mainBundle.executablePath.fileSystemRepresentation};
    v.imeTest=smoke && fixture==1;
    v.offscreenScroll=testing && smoke && ((fixture==2 && getenv("WB_SCROLL_LAYOUT")) ||
        getenv("WB_SURFACE_OPTIONS") || getenv("WB_GRAB_LAYOUT") ||
        (getenv("WB_SCREENSHOTS") && getenv("WB_CAPTURE_TERMINAL_FRAMES")));
    if(v.offscreenScroll && getenv("WB_SCROLL_LAYOUT"))fprintf(stderr,"Scroll layout offscreen=1 foreground_test=0\n");
    ghostty_env_var_s schemeOut={.key="WB_SCHEME_FILE",.value=NULL};
    if(smoke && testing && getenv("WB_SCHEME_TEST")){
        NSString *dir=[NSString stringWithUTF8String:getenv("WB_SCHEME_TEST")];
        schemeOut.value=[dir stringByAppendingPathComponent:@(created+1).stringValue].fileSystemRepresentation;
    }
#ifdef WB_STARTUP_METRICS
    if(smoke && testing) {
        cfg.command=getenv("WB_SCROLL_METRICS")
            ? "/bin/sh -c '/usr/bin/seq 1 8000; echo WBReady321; exec /bin/cat'"
            : "/usr/bin/env PS1=WBReady321 /bin/zsh -fi";
    } else
#endif
    if(smoke && testing && getenv("WB_SURFACE_OPTIONS") && created>=2){
        // The options regression controls a private config, with its own
        // command, env, input, and wait-after-command settings.
        cfg.command=NULL;
    }else if(smoke && testing && schemeOut.value){
        cfg.command="/bin/zsh -f -c 'stty raw -echo || exit 90; "
            "printf \"\\033[?2031h\\033[?996n\"; "
            "while IFS= read -r -d n report; do "
            "print -r -- \"$report\" >> \"$WB_SCHEME_FILE\"; done'";
        cfg.env_vars=&schemeOut;cfg.env_var_count=1;
    }else if(smoke && testing && getenv("WB_KITTY_TEST")){
        cfg.command="/bin/sh -c 'exec \"$WB_KITTY_EXE\" --kitty-peer'";
        cfg.env_vars=&peer;cfg.env_var_count=1;
    }else if(smoke) {
        switch(fixture) {
            case 1: cfg.command="/bin/sh -c 'stty raw -echo && exec /bin/cat'"; break;
            case 2: cfg.command="/bin/sh -c 'sleep 1; /usr/bin/seq 1 100000; echo M0-END-100000; exec /bin/cat'"; break;
            case 3: cfg.command="/bin/sh -c 'exit 37'"; break;
            default:
                // An explicit surface command forces wait-after-command. Use the
                // isolated config's cat for the normal shell exit checks.
                if(testing && wbHasCommandLine && !strcmp(getenv("WB_PROJECT_REQUEST") ?: "", "shell-cli")){
                    // The isolated regression supplies its own -e command.
                    break;
                }
                if(testing && !command && directory && getenv("WB_SERVICE_TEST")){
                    cfg.command="/bin/sh -c 'if test -f selected.command; then pwd -P > service-cwd; fi; exec /bin/cat'";
                }else if(testing && !command && directory && getenv("WB_MANAGED_TEST")){
                    cfg.command="/bin/sh -c 'IFS= read -r first && test \"$first\" = WB-LOGIN-INPUT && "
                        "test -f 编辑.txt && test -z \"$GHOSTTY_QUICK_TERMINAL$WORKBENCH_CLI$WORKBENCH_PROJECT\" && "
                        "echo NORMAL > .git/ordinary-ok; exec /bin/cat'";
                }else if(quick && testing && getenv("WB_QUICK_TEST")){
                    cfg.initial_input="quick-input\n";
                    cfg.command="/bin/sh -c 'IFS= read -r first && test \"$first\" = quick-input || exit 89; "
                        "IFS= read -r line || exit 90; test \"$GHOSTTY_QUICK_TERMINAL\" = 1 && test \"$WB_QUICK_BASE\" = kept || exit 91; "
                        "echo QUICK-ENV; pwd -P; exec /bin/cat'";
                }else if(!directory && testing && getenv("WB_QUICK_TEST")){
                    cfg.command="/bin/sh -c 'IFS= read -r first && test \"$first\" = ordinary-input || exit 92; "
                        "test \"$GHOSTTY_QUICK_TERMINAL\" = ordinary-test && test \"$WB_QUICK_BASE\" = kept || exit 93; "
                        "echo ORDINARY-ENV; exec /bin/cat'";
                }else if(getenv("WB_PROJECT_REQUEST") && [v.startingDirectory.lastPathComponent isEqual:@"源代码"])
                    cfg.command="/bin/sh -c 'test -f 例子.txt && echo RestoredFileHere; exec /bin/cat'";
                else if(initial)cfg.command="/bin/zsh -f";
                else if(!wbConfiguredCat || wbConfiguredCat!=wbBaseConfig)cfg.command="/bin/cat";
                break;
        }
    }
#else
    if(smoke||fixture)return NULL;
#endif
    if(cli && command)cfg.command=command;
    if (!cli && command) {
        cfg.context=GHOSTTY_SURFACE_CONTEXT_SPLIT;
        cfg.command=command;
        cfg.wait_after_command=true;
    }
    ghostty_env_var_s quickFlag=wbQuickFlag;
    if(request){
        // wbApplyConfiguration allocates exactly the script's entry count.
        // Never pass a stack array or a prepopulated count to it.
        cfg.env_vars=NULL;
        cfg.env_var_count=0;
        if(!wbApplyConfiguration(request,&cfg) || (quick && !wbQuickScriptEnvironment(&cfg))){
            free(cfg.env_vars);
            return NULL;
        }
    }else if(quick){
        cfg.env_vars=&quickFlag;
        cfg.env_var_count=1;
    }
    v.surface=ghostty_surface_new(engine,&cfg);
    if(request)free(cfg.env_vars);
    if(!v.surface) return NULL;
    wbStartPressMonitor();
    [v registerForDraggedTypes:@[NSPasteboardTypeString,NSPasteboardTypeFileURL]];
    if(!v.startingDirectory){
        // This is the child's own initial pwd even if no subsequent terminal
        // is allowed to inherit it. The snapshot has a length, not a sentinel.
        ghostty_string_s pwd=ghostty_surface_pwd(v.surface);
        bool inherited=!directory && !pwd.ptr;
        if(pwd.ptr && pwd.len)wbRememberStart(cfg.userdata,(const uint8_t *)pwd.ptr,pwd.len);
        ghostty_string_free(pwd);
        if(!v.startingDirectory)wb_cwd(cfg.userdata,cfg.userdata,wbRememberStart);
        v.startingDirectory=wbLaunchDirectory(v.startingDirectory,inherited);
    }
    ++created;
    return (__bridge_retained void *)v;
}
// A launch failure still owns a project tab and its GPUI focus handle.
// Keep the view detached and surface-less until the user chooses a launch.
// In particular there is no shell, PTY, input target or child to shut down.
void *wb_terminal_launcher(void) {
    return (__bridge_retained void *)[[WBTerminal alloc] initWithFrame:NSZeroRect];
}
void *wb_terminal(const char *directory,bool smoke,unsigned fixture,const char *cli,const char *command,const char *initial,void *request,bool quick){
    return wbMakeTerminal(directory,smoke,fixture,cli,command,initial,request,
        quick?GHOSTTY_SURFACE_CONTEXT_SPLIT:GHOSTTY_SURFACE_CONTEXT_WINDOW,0,quick);
}
void *wb_child_shell(const char *directory,bool smoke,ghostty_surface_context_e context,float fontSize,bool quick){
    return wbMakeTerminal(directory,smoke,0,NULL,NULL,NULL,NULL,context,fontSize,quick);
}
#include "ruler.inc"
#include "caret.inc"
@interface WBSourceView : WBLineTextView
@property(nonatomic,readonly) BOOL gpuiAccessibilityFocusRequested;
@property(nonatomic,weak) WBTerminal *fontSurface;
@property(nonatomic,strong) NSFont *terminalFace,*documentFace;
@property(nonatomic) uint64_t faceEpoch;
@property(nonatomic) BOOL needsStyle;
@property(nonatomic) BOOL diffStyle;
@property(nonatomic) int codexAction;
@property(nonatomic) NSUInteger taskLink;
@property(nonatomic) BOOL taskLog;
@property(nonatomic) BOOL taskOutput;
@property(nonatomic) NSRange actionRange;
@property(nonatomic) uint64_t revision;
@property(nonatomic,strong) NSUndoManager *sourceUndo;
@property(nonatomic,copy) NSString *commentMarker;
@property(nonatomic,strong) NSData *syntaxSpans;
@property(nonatomic) BOOL orderedSpans;
@property(nonatomic) NSRange painted;
@property(nonatomic) BOOL paintScheduled;
@end
static void wb_visible_syntax(WBSourceView *text);
@implementation WBSourceView
#include "accessibility_focus.inc"
- (void)viewportChanged:(NSNotification *)note {
    if(self.paintScheduled||!self.syntaxSpans.length)return;
    self.paintScheduled=YES;
    __weak WBSourceView *weak=self;
    dispatch_async(dispatch_get_main_queue(),^{
        WBSourceView *view=weak;
        if(!view)return;
        @autoreleasepool { wb_visible_syntax(view); }
        view.paintScheduled=NO;
    });
}
- (void)viewDidUnhide {
    [super viewDidUnhide];
    [self viewportChanged:nil];
}
- (void)viewDidMoveToWindow{
    [super viewDidMoveToWindow];
    if(self.window)[self viewportChanged:nil];
}
- (void)clickedOnLink:(id)link atIndex:(NSUInteger)index {
    if(self.taskLog && [link isKindOfClass:NSNumber.class]){
        self.taskLink=[link unsignedIntegerValue];
        return;
    }
    [super clickedOnLink:link atIndex:index];
}
- (NSMenu *)menuForEvent:(NSEvent *)event {
    NSMenu *menu=[super menuForEvent:event] ?: [NSMenu new];
    if(!self.taskLog && !self.hasMarkedText)[self addContextItems:menu];
    return menu;
}
- (void)addContextItems:(NSMenu *)menu {
    BOOL selected=self.selectedRange.length>0;
    if(menu.numberOfItems)[menu addItem:NSMenuItem.separatorItem];
    NSArray *titles=selected?@[@"发送所选内容到 Codex",@"将所选内容加入 Codex 上下文"]:@[@"发送位置到 Codex",@"将位置加入 Codex 上下文"];
    for(int i=0;i<2;i++){
        NSMenuItem *item=[menu addItemWithTitle:titles[i] action:@selector(workbenchContext:) keyEquivalent:@""];
        item.target=self;
        item.tag=i+1;
    }
}
- (void)workbenchContext:(NSMenuItem *)sender {
    if(self.hasMarkedText || self.selectedRange.location==NSNotFound)return;
    self.actionRange=self.selectedRange;
    self.codexAction=(int)sender.tag;
}
- (NSUndoManager *)undoManager {
    if (!_sourceUndo) _sourceUndo=[NSUndoManager new];
    return _sourceUndo;
}
- (void)didChangeText {
    self.codexAction=0;
    self.revision++;
    self.syntaxSpans=nil;
    [(WBLineRuler *)self.enclosingScrollView.verticalRulerView finishEdit];
    [super didChangeText];
}
@end
static WBSourceView *wb_source(void *ptr) {
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    return scroll.documentView;
}
int wb_context_action(void *ptr){
    WBSourceView *view=wb_source(ptr);
    int action=view.codexAction;
    view.codexAction=0;
    return action && !view.hasMarkedText && NSEqualRanges(view.actionRange,view.selectedRange)?action:0;
}
bool wb_context_probe(void *ptr){
    WBSourceView *view=wb_source(ptr);
    if(!testing || !view.window || !view.selectedRange.length)return false;
#ifdef WB_FIXTURES
    if(!wbCopyProbe())return false;
#endif
    // Exercise the actual menu command on the current selection without
    // synthesizing a right click, which may make AppKit select another word.
    NSMenu *menu=[NSMenu new];
    [view addContextItems:menu];
    NSMenuItem *item=menu.itemArray.lastObject;
    if(item.action!=@selector(workbenchContext:) || item.tag!=2)return false;
    [menu performActionForItemAtIndex:menu.numberOfItems-1];
    return view.codexAction==2;
}
static NSFont *wbInterfaceFont, *wbEditorFont,*wbPaletteFont,*wbTreeFont;
#include "input.inc"
#include "tooltip.inc"
#include "query.inc"
#include "search_preview.inc"
#include "fonts.inc"
#include "highlight.inc"
static void wbAddLocationLinks(NSMutableAttributedString *storage,const size_t *pairs,size_t count,size_t kept){
    for(size_t i=0;i<count;i++){
        size_t a=pairs[2*i],length=pairs[2*i+1];
        if(a>storage.length || length>storage.length-a || !length)continue;
        [storage addAttribute:NSLinkAttributeName value:@(kept+i+1) range:NSMakeRange(a,length)];
    }
}
void wb_task_links(void *ptr,const size_t *pairs,size_t count){
    WBSourceView *view=wb_source(ptr);
    view.taskLog=YES;
    if(view.diffStyle)wbLocationStyle(view,view.textColor);
    view.taskLink=0;
    view.enclosingScrollView.rulersVisible=NO;
    [view.textStorage beginEditing];
    [view.textStorage removeAttribute:NSLinkAttributeName range:NSMakeRange(0,view.string.length)];
    wbAddLocationLinks(view.textStorage,pairs,count,0);
    [view.textStorage endEditing];
    [view scrollRangeToVisible:NSMakeRange(view.string.length,0)];
}
// Refresh a running task while the reader may be selecting or scrolling.
// Both the link ranges supplied by Rust and the AppKit selection use UTF-16.
void wb_task_output(void *ptr,size_t offset,size_t kept,const uint8_t *data,size_t len,const size_t *pairs,size_t count){
    WBSourceView *view=wb_source(ptr);
    NSScrollView *scroll=view.enclosingScrollView;
    if(!view.taskOutput){
        view.taskLog=YES;
        view.taskOutput=YES;
        wbWideTextView(view,NSMakeSize(3,5));
        view.allowsUndo=NO;
        wbLocationStyle(view,view.textColor);
    }
    NSString *text=[[NSString alloc] initWithBytes:data length:len encoding:NSUTF8StringEncoding];
    if(!text)return;
    NSFont *font=view.documentFace ?: view.font;
    NSColor *ink=wbEditorForeground ?: wbRGB(0xe1e5ef);
    NSMutableAttributedString *content=[[NSMutableAttributedString alloc] initWithString:text
        attributes:@{NSFontAttributeName:font, NSForegroundColorAttributeName:ink}];
    wbAddLocationLinks(content,pairs,count,kept);
    NSRange selection=view.selectedRange;
    NSPoint origin=scroll.contentView.bounds.origin;
    view.taskLink=0;
    if(offset>view.textStorage.length)return;
    [view.textStorage replaceCharactersInRange:NSMakeRange(offset,view.textStorage.length-offset)
                       withAttributedString:content];
    NSUInteger length=view.textStorage.length;
    selection.location=MIN(selection.location,length);
    selection.length=MIN(selection.length,length-selection.location);
    [view setSelectedRange:selection];
    wbRestoreTaskViewport(view,origin);
}
#ifdef WB_FIXTURES
bool wb_fixture_task_log(void *ptr,int action){
    WBSourceView *v=wb_source(ptr);
    NSScrollView *scroll=v.enclosingScrollView;
    if(action<0 && testing){
        fprintf(stderr,"Task host attached=%d hidden=%d interactive=%d selectable=%d editable=%d wide=%d wrap=%d scrollers=%d autohide=%d ruler=%d background=%d,%d origin=%s clip=%s frame=%s inset=%s\n",
            v.window!=nil,v.isHiddenOrHasHiddenAncestor,v.taskOutput,v.isSelectable,v.isEditable,v.isHorizontallyResizable,
            v.textContainer.widthTracksTextView,scroll.hasHorizontalScroller,scroll.autohidesScrollers,scroll.rulersVisible,
            scroll.drawsBackground,v.drawsBackground,NSStringFromPoint(scroll.contentView.bounds.origin).UTF8String,
            NSStringFromSize(scroll.contentSize).UTF8String,NSStringFromSize(v.frame.size).UTF8String,
            NSStringFromSize(v.textContainerInset).UTF8String);
    }
    if(!testing || !v.window || !v.taskOutput || v.isHiddenOrHasHiddenAncestor ||
        !v.isSelectable || v.isEditable || !v.isHorizontallyResizable || v.textContainer.widthTracksTextView ||
        !scroll.hasHorizontalScroller || !scroll.autohidesScrollers || scroll.rulersVisible ||
        scroll.drawsBackground || v.drawsBackground || !NSEqualSizes(v.textContainerInset,NSMakeSize(3,5)))return false;
    NSRange selected=[v.string rangeOfString:@"选区😀"];
    NSRange file=[v.string rangeOfString:@"src/记录.ts:3:5"];
    if(selected.location==NSNotFound || file.location==NSNotFound)return false;
    NSRange span;
    // Fallback fonts split Chinese filenames into several attribute runs.
    // Inspect the longest contiguous link, independent of the glyph faces.
    id link=[v.textStorage attribute:NSLinkAttributeName atIndex:file.location longestEffectiveRange:&span inRange:NSMakeRange(0,v.string.length)];
    if(action<0){
        fprintf(stderr,"Task link present=%d range=%s expected=%s hand=%d line=%d color=%d\n",
            [link isEqual:@1],NSStringFromRange(span).UTF8String,NSStringFromRange(file).UTF8String,
            [v.linkTextAttributes[NSCursorAttributeName] isEqual:NSCursor.pointingHandCursor],
            [v.linkTextAttributes[NSUnderlineStyleAttributeName] isEqual:@(NSUnderlineStyleSingle)],
            [v.linkTextAttributes[NSForegroundColorAttributeName] isEqual:v.textColor]);
        return false;
    }
    if(![link isEqual:@1] || !NSEqualRanges(span,file) ||
        ![v.linkTextAttributes[NSUnderlineStyleAttributeName] isEqual:@(NSUnderlineStyleSingle)] ||
        ![v.linkTextAttributes[NSCursorAttributeName] isEqual:NSCursor.pointingHandCursor] ||
        ![v.linkTextAttributes[NSForegroundColorAttributeName] isEqual:v.textColor])return false;
    if(action==1){
        [v setSelectedRange:selected];
        [scroll.contentView scrollToPoint:NSMakePoint(130,420)];
        [scroll reflectScrolledClipView:scroll.contentView];
    }
    NSPoint origin=scroll.contentView.bounds.origin;
    if(action==0)return NSEqualPoints(origin,NSZeroPoint);
    fprintf(stderr,"Task viewport phase=%d origin=%s selection=%s size=%s\n",
            action,NSStringFromPoint(origin).UTF8String,NSStringFromRange(v.selectedRange).UTF8String,
            NSStringFromSize(v.frame.size).UTF8String);
    if(!NSEqualRanges(v.selectedRange,selected) || !NSEqualPoints(origin,NSMakePoint(130,420)))return false;
    if(action==3){
        [v scrollRangeToVisible:file];
        [v clickedOnLink:link atIndex:file.location];
        return v.taskLink==1;
    }
    return true;
}
bool wb_click_header(void *ptr){
    WBSourceView *v=wb_source(ptr);
    NSRange r=[v.string rangeOfString:@"@@ -"];
    if(!testing || !v.window || r.location==NSNotFound)return false;
    NSRange span;
    id link=[v.textStorage attribute:NSLinkAttributeName atIndex:r.location effectiveRange:&span];
    if(!link || span.location!=r.location || span.length<6)return false;
    [v clickedOnLink:link atIndex:r.location];
    return v.taskLink!=0;
}
#endif
size_t wb_take_link(void *ptr){
    WBSourceView *view=wb_source(ptr);
    NSUInteger link=view.taskLink;
    view.taskLink=0;
    return link;
}
bool wb_edit_probe(void *ptr) {
    WBSourceView *text=wb_source(ptr);
    if(!testing || !text.isEditable || !text.window) return false;
    [text insertText:@"修改😀" replacementRange:NSMakeRange(0,text.string.length)];
#ifdef WB_FIXTURES
    // A timer-driven edit doesn't finish a user event. When the display
    // sleeps, AppKit may otherwise coalesce two independent test inputs.
    // Wake this application's own event loop without sending a key or
    // modifying the editor's undo groups.
    const char *scenario=getenv("WB_CATALOG_TEST");
    if(scenario && !strcmp(scenario,"window-find")){
        NSEvent *wake=[NSEvent otherEventWithType:NSEventTypeApplicationDefined
            location:NSZeroPoint modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:text.window.windowNumber context:nil subtype:0 data1:0 data2:0];
        [NSApp postEvent:wake atStart:NO];
        fprintf(stderr,"Source history event boundary\n");
    }
#endif
    return [text.string isEqualToString:@"修改😀"];
}
void wb_project_editor(void *ptr) {
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    scroll.autohidesScrollers=YES;
    scroll.clipsToBounds=YES;
    [wb_source(ptr) enableCaretBand];
    [(WBLineRuler *)scroll.verticalRulerView observeStorage:wb_source(ptr).textStorage];
}
void wb_editable(void *ptr, bool enabled) {
    wb_source(ptr).editable=enabled;
}
uint64_t wb_revision(void *ptr) {
    return wb_source(ptr).revision;
}
bool wb_composing(void *ptr) {
    return wb_source(ptr).hasMarkedText;
}
size_t wb_text_length(void *ptr) {
    return wb_source(ptr).textStorage.length;
}
#include "source_utf8.inc"
size_t wb_copy_source(void *ptr,uint8_t *buf,size_t capacity) {
    return wbCopyBoundedUTF8(wb_source(ptr).string,buf,capacity);
}
bool wb_matches_source(void *ptr,const uint8_t *expected,size_t size,size_t length) {
    return wbSourceMatchesText(wb_source(ptr).string,expected,size,length);
}
void wb_read_source(void *ptr, void *context, void (*receive)(void *,const unsigned char *,size_t)) {
    NSData *data=[wb_source(ptr).string dataUsingEncoding:NSUTF8StringEncoding];
    if(data) receive(context,data.bytes,data.length);
}
void *wb_editor(void) {
    NSScrollView *scroll=[[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,640,360)];
    scroll.hasVerticalScroller=YES;
    WBSourceView *text=[[WBSourceView alloc] initWithFrame:scroll.bounds];
    text.allowsUndo=YES;
    text.usesFindBar=YES;
    text.incrementalSearchingEnabled=YES;
    text.automaticQuoteSubstitutionEnabled=NO;
    text.automaticDashSubstitutionEnabled=NO;
    text.automaticTextReplacementEnabled=NO;
    text.automaticSpellingCorrectionEnabled=NO;
    text.verticallyResizable=YES;
    text.autoresizingMask=NSViewWidthSizable;
    text.textContainer.widthTracksTextView=YES;
    text.textContainerInset=NSMakeSize(8,7);
    text.richText=NO;
    text.editable=NO;
    text.selectable=YES;
    if(!wbEditors)wbEditors=[NSHashTable weakObjectsHashTable];
    [wbEditors addObject:text];
    scroll.documentView=text;
    wbApplyEditorStyle(text);
    NSClipView *clip=scroll.contentView;
    clip.postsBoundsChangedNotifications=YES;
    clip.postsFrameChangedNotifications=YES;
    for(NSNotificationName notification in @[NSViewBoundsDidChangeNotification,NSViewFrameDidChangeNotification]){
        [NSNotificationCenter.defaultCenter addObserver:text selector:@selector(viewportChanged:) name:notification object:clip];
    }
    WBLineRuler *ruler=[[WBLineRuler alloc] initWithScrollView:scroll orientation:NSVerticalRuler];
    // The ruler can receive a dirty rect covering the entire clip view.
    ruler.clipsToBounds=YES;
    ruler.clientView=text;
    scroll.verticalRulerView=ruler;
    scroll.hasVerticalRuler=YES;
    scroll.rulersVisible=YES;
    [ruler rebuild];
    return (__bridge_retained void *)scroll;
}
@interface WBSearch : WBInput
@property(nonatomic) uint32_t previewRing;
@property(nonatomic,weak) NSView *destination;
@property(nonatomic,strong) NSColor *terminalFill;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) BOOL matched, missed, backwards;
@property(nonatomic,copy) NSString *lastTerminal;
- (void)searchBackwards:(BOOL)backwards;
- (void)applyQuery;
- (void)scheduleSearch;
- (void)seedNeedle:(NSString *)text;
- (void)readNeedle:(NSNotification *)note;
@end
static char wbWebThumbnail,wbWebGeneration;
static void wbInvalidateWebThumbnail(WKWebView *web){
    objc_setAssociatedObject(web,&wbWebThumbnail,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    objc_setAssociatedObject(web,&wbWebGeneration,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}
#include "preview.inc"
#include "popover.inc"
#include "document_keys.inc"
void *wb_web(void) {
    WKWebViewConfiguration *cfg=[WKWebViewConfiguration new];
    cfg.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
    cfg.defaultWebpagePreferences.allowsContentJavaScript=NO;
    WBPreview *handler=[WBPreview new];
    [cfg setURLSchemeHandler:handler forURLScheme:@"wb-preview"];
    WKWebView *web=[[WKWebView alloc] initWithFrame:NSMakeRect(0,0,640,360) configuration:cfg];
    web.navigationDelegate=handler;
    web.underPageBackgroundColor=[NSColor colorWithSRGBRed:.10 green:.11 blue:.14 alpha:1];
    return (__bridge_retained void *)web;
}
void wb_load(void *ptr,const char *contents,bool useInitialSelection) {
    id view=(__bridge id)ptr;
    NSString *s=[NSString stringWithUTF8String:contents];
    if([view isKindOfClass:NSScrollView.class]){
        WBSourceView *editor=[view documentView];
        [editor.undoManager removeAllActions];
        wb_highlight(ptr,NULL,0);
        WBLineRuler *ruler=(WBLineRuler *)editor.enclosingScrollView.verticalRulerView;
        ruler.loading=YES;
        editor.string=s;
        ruler.loading=NO;
        // AppKit may substitute the first glyph's fallback face when replacing
        // all content. Start the next document with its own configured face.
        if(editor.documentFace)editor.font=editor.documentFace;
        if(editor.enclosingScrollView.rulersVisible)[ruler rebuild];
        [(WBSourceView *)editor setCodexAction:0];
        [(WBSourceView *)editor setRevision:0];
        if(!useInitialSelection){
            [editor setSelectedRange:NSMakeRange(0,0)];
            [editor scrollRangeToVisible:NSMakeRange(0,0)];
        }
    } else {
        wbInvalidateWebThumbnail(view);
        [(WKWebView *)view loadHTMLString:s baseURL:nil];
    }
}

static NSPasteboard *wbTerminalFindBoard(void){
#ifdef WB_FIXTURES
    // Interactive PTY probes drive an ordinary window, outside smoke mode.
    // Their search terms must stay off the user's shared Find pasteboard.
    if(testing || getenv("WB_PRIVATE_TERMINAL_FIND")){
        static NSPasteboard *privateFind;
        if(!privateFind)privateFind=[NSPasteboard pasteboardWithUniqueName];
        return privateFind;
    }
#endif
    return [NSPasteboard pasteboardWithName:NSPasteboardNameFind];
}
extern uint32_t wb_terminal_find_delay(const uint8_t *,size_t);

@implementation WBSearch
- (void)syncPreviewWidth {
    if(![self.destination isKindOfClass:WKWebView.class])return;
    // The single-line editor can grow for a long query. For short or empty
    // queries it still needs to cover the visible field after reattachment.
    CGFloat width=self.contentSize.width;
    if(self.input.minSize.width!=width)
        self.input.minSize=NSMakeSize(width,self.input.minSize.height);
}
- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    [self syncPreviewWidth];
}
- (void)applyUnmarkedStyle {
    [super applyUnmarkedStyle];
    BOOL terminal=[self.destination isKindOfClass:WBTerminal.class];
    self.drawsBackground=YES;
    if(terminal && self.terminalFill)self.backgroundColor=self.terminalFill;
    self.input.drawsBackground=!terminal;
    BOOL preview=[self.destination isKindOfClass:WKWebView.class];
    self.input.textContainer.lineFragmentPadding=terminal?0:(preview?4:5);
    self.input.minSize=NSMakeSize(0,terminal?16:20);
    if(preview) {
        NSColor *base=wbBackground ?: wbRGB(0x181b21);
        BOOL night=[[base colorUsingColorSpace:NSColorSpace.sRGBColorSpace] brightnessComponent]<0.5;
        self.backgroundColor=self.input.backgroundColor=night?wbRGB(0x2a2c33):NSColor.whiteColor;
    }
    [self syncPreviewWidth];
    self.input.textContainerInset=NSMakeSize(0,terminal?0:(preview?2:3));
    if(preview)self.input.insertionPointColor=NSColor.controlAccentColor;
    NSMutableDictionary *selection=[self.input.selectedTextAttributes mutableCopy];
    selection[NSForegroundColorAttributeName]=self.input.textColor;
    self.input.selectedTextAttributes=selection;
}
- (void)setPlaceholderAttributedString:(NSAttributedString *)value {
    [super setPlaceholderAttributedString:value];
    if([self.destination isKindOfClass:WKWebView.class] && self.input.hint){
        NSMutableAttributedString *hint=[self.input.hint mutableCopy];
        [hint addAttribute:NSForegroundColorAttributeName value:NSColor.placeholderTextColor
                     range:NSMakeRange(0,hint.length)];
        self.input.hint=hint;
    }
}
- (void)publishNeedle {
    if(self.input.hasMarkedText || ![self.destination isKindOfClass:WBTerminal.class])return;
    NSPasteboard *board=wbTerminalFindBoard();
    NSString *text=self.stringValue;
    if([text isEqual:[board stringForType:NSPasteboardTypeString]])return;
    [board clearContents];
    [board setString:text forType:NSPasteboardTypeString];
}
- (void)readNeedle:(NSNotification *)note {
    if(self.input.hasMarkedText || ![self.destination isKindOfClass:WBTerminal.class])return;
    // Only a mounted overlay follows application activation. A retained
    // split keeps its own query until undo. Initial seeding passes nil.
    if(note && (((WBTerminal *)self.destination).parked || !self.window || self.hiddenOrHasHiddenAncestor))return;
    NSString *text=[wbTerminalFindBoard() stringForType:NSPasteboardTypeString];
    if(text && ![text isEqual:self.stringValue]){
        self.stringValue=text;
        [self.input setSelectedRange:NSMakeRange(0,text.length)];
        [self scheduleSearch];
    }
}
- (void)seedNeedle:(NSString *)text {
    if(!text.length || self.input.hasMarkedText || ![self.destination isKindOfClass:WBTerminal.class])return;
    self.stringValue=text;
    [self publishNeedle];
    [self scheduleSearch];
}
- (void)textDidChange:(NSNotification *)note {
    [self publishNeedle];
    [self scheduleSearch];
}
- (void)scheduleSearch {
    NSUInteger token=++_generation;
    if(self.input.hasMarkedText)return;
    _backwards=NO;
    _matched=_missed=NO;
    BOOL terminal=[self.destination isKindOfClass:WBTerminal.class];
    uint32_t delay=160;
    if(terminal){
        NSString *text=self.stringValue;
        if([text isEqual:self.lastTerminal])return;
        delay=wb_terminal_find_delay((const uint8_t *)text.UTF8String,[text lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
        if(!delay){[self applyQuery];return;}
    }
    __weak WBSearch *weak=self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,delay*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        WBSearch *field=weak;
        if(token==field.generation && field.destination && !field.input.hasMarkedText)[field applyQuery];
    });
}
- (BOOL)textView:(NSTextView *)textView doCommandBySelector:(SEL)cmd {
    if(textView.hasMarkedText)return NO;
    if(cmd==@selector(insertNewline:)){
        [self searchBackwards:(NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift)!=0];return YES;
    }
    return NO;
}
- (void)applyQuery {
    if(self.input.hasMarkedText)return;
    if(![self.destination isKindOfClass:WBTerminal.class]){
        [self searchBackwards:NO];
        return;
    }
    WBTerminal *v=(WBTerminal *)self.destination;
    NSString *needle=self.stringValue;
    if(!v.surface || [needle isEqual:self.lastTerminal])return;
    // Ghostty owns the count and current index. It resets both on a new
    // search, but deliberately sends no updates for an ASCII case-only edit.
    // Clearing the field stops the thread and keeps the overlay open.
    if(!needle.length)v.searchTotal=v.searchSelected=-1;
    self.lastTerminal=needle;
    NSString *cmd=[@"search:" stringByAppendingString:needle];
    ghostty_surface_binding_action(v.surface,cmd.UTF8String,[cmd lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
    v.searchEnded=NO;
}
- (void)searchBackwards:(BOOL)backwards {
    if(self.input.hasMarkedText)return;
    NSView *dest=self.destination;
    if([dest isKindOfClass:WBTerminal.class]){
        // Navigate the current matches without cancelling a pending edit.
        WBTerminal *v=(WBTerminal *)dest;
        const char *cmd=backwards?"navigate_search:previous":"navigate_search:next";
        if(v.surface)ghostty_surface_binding_action(v.surface,cmd,strlen(cmd));
        return;
    }
    NSUInteger generation=++_generation;
    _matched=NO;
    _missed=NO;
    NSString *needle=self.stringValue;
    if(!needle.length)return;
    if ([dest isKindOfClass:WKWebView.class]) {
        WBPreview *handler=(WBPreview *)[(WKWebView *)dest navigationDelegate];
        self.backwards=backwards;
        // The active document's delegate will replay the latest request
        // after navigation. Never search the previous or failed document.
        if(handler.navigation || (handler.file && !handler.loaded)) return;
#ifdef WB_FIXTURES
        if(testing) { handler.findCount++; handler.lastBackwards=backwards; }
#endif
        WKFindConfiguration *config=[WKFindConfiguration new];
        config.backwards=backwards;
        config.wraps=YES;
        __weak WBSearch *field=self;
        [(WKWebView *)dest findString:needle withConfiguration:config completionHandler:^(WKFindResult *result){
            WBSearch *current=field;
            if(!current || generation!=current.generation || current.input.hasMarkedText) return;
            current.matched=result.matchFound;
            current.missed=!result.matchFound;
        }];
    } else if ([dest isKindOfClass:NSScrollView.class]) {
        NSTextView *v=(NSTextView *)[(NSScrollView *)dest documentView];
        NSUInteger start=MIN(NSMaxRange(v.selectedRange),v.string.length);
        NSStringCompareOptions options=NSCaseInsensitiveSearch | (backwards ? NSBackwardsSearch : 0);
        NSRange range=backwards ? NSMakeRange(0,MIN(v.selectedRange.location,v.string.length)) : NSMakeRange(start,v.string.length-start);
        NSRange match=[v.string rangeOfString:needle options:options range:range];
        if(match.location==NSNotFound) match=[v.string rangeOfString:needle options:options];
        if(match.location!=NSNotFound) {
            self.matched=YES;
            v.selectedRange=match;
            [v scrollRangeToVisible:match];
            [v showFindIndicatorForRange:match];
        } else self.missed=YES;
    }
}
@end
void wb_search_step(void *bar,bool backwards) {
    [(__bridge WBSearch *)bar searchBackwards:backwards];
}
void wb_search_count(void *ptr, intptr_t *counts){
    WBSearch *field=(__bridge WBSearch *)ptr;
    if(!field.stringValue.length||![field.destination isKindOfClass:WBTerminal.class])return;
    WBTerminal *t=(WBTerminal *)field.destination;
    counts[0]=t.searchSelected;
    counts[1]=t.searchTotal;
}
#ifdef WB_FIXTURES
bool wb_fixture_editor_draft(void *ptr){
    WBSourceView *editor=wb_source(ptr);
    if(!testing || !editor.editable || editor.hasMarkedText)return false;
    const uint64_t before=editor.revision;
    [editor insertText:@"崩溃前未保存的变更😀\ne\u0301\n" replacementRange:NSMakeRange(0,editor.string.length)];
    [editor setSelectedRange:NSMakeRange(4,2)];
    return editor.revision!=before;
}
bool wb_fixture_source_mark(void *ptr,bool begin){
    WBSourceView *editor=wb_source(ptr);
    if(!testing || !editor.window.keyWindow || !editor.editable)return false;
    if(begin){
        if(editor.hasMarkedText || ![editor.window makeFirstResponder:editor])return false;
        [editor setSelectedRange:NSMakeRange(editor.string.length,0)];
        [editor setMarkedText:@"pin" selectedRange:NSMakeRange(3,0)
             replacementRange:NSMakeRange(NSNotFound,0)];
        return editor.hasMarkedText;
    }
    if(editor.window.firstResponder!=editor || !editor.hasMarkedText)return false;
    [editor insertText:@"" replacementRange:editor.markedRange];
    return !editor.hasMarkedText;
}
#endif
bool wb_find_source(void *ptr,int command){
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    WBSourceView *text=scroll.documentView;
    if(!scroll.window)return false;
    // Reading visibility must not dismiss a live bar during IME composition.
    if(command==4)return scroll.findBarVisible;
    if(command==5)return scroll.window.firstResponder==text && !text.hiddenOrHasHiddenAncestor;
    if(text.hasMarkedText)return false;
    NSMenuItem *item=[NSMenuItem new];
    switch(command){
        case 0:item.tag=NSTextFinderActionShowFindInterface;break;
        case 1:item.tag=NSTextFinderActionNextMatch;break;
        case 2:item.tag=NSTextFinderActionPreviousMatch;break;
        case 3:item.tag=NSTextFinderActionHideFindInterface;break;
        default:return false;
    }
    [text performTextFinderAction:item];
#ifdef WB_FIXTURES
    if(testing && command==1 && getenv("WB_CATALOG_TEST"))
        fprintf(stderr,"Window find native_next=true\n");
    if(testing && getenv("WB_GIT_DRAFT_TEST") && scroll.window.sheetParent && text.showsCaretBand)
        fprintf(stderr,"Merge find native=%d\n",command);
#endif
    return true;
}
bool wb_terminal_locked(void *ptr){return [(__bridge WBTerminal *)ptr locked];}
bool wb_terminal_command(void *ptr,const char *command){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface)return false;
    if(!strcmp(command,"paste_from_selection")){
        if(v.locked||v.hasMarkedText||v.window.firstResponder!=v||
           !wbPasteText(wbSelectionBoard(),NO).length)return false;
    }
    return ghostty_surface_binding_action(v.surface,command,strlen(command));
}
bool wb_has_terminal_selection(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    return v.surface && ghostty_surface_has_selection(v.surface);
}
bool wb_find_selected(void *bar){
    WBSearch *field=(__bridge WBSearch *)bar;
    if(![field.destination isKindOfClass:WBTerminal.class])return false;
    WBTerminal *v=(WBTerminal *)field.destination;
    ghostty_text_s sel={0};
    if(!v.surface||!ghostty_surface_read_selection(v.surface,&sel))return false;
    NSString *text=[[NSString alloc] initWithBytes:sel.text length:sel.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(v.surface,&sel);
    if(!text.length)return false;
    [field seedNeedle:text];
    return true;
}
bool wb_terminal_find_nonempty(void *ptr){
    WBSearch *field=(__bridge WBSearch *)ptr;
    return [field.destination isKindOfClass:WBTerminal.class] && field.stringValue.length!=0;
}
// The embedded NSScrollView occupies a hole in GPUI's overlay. Paint the
// field backing here so its transparent text view cannot expose the PTY.
void wb_terminal_find_background(void *ptr,uint32_t rgb){
    WBSearch *field=(__bridge WBSearch *)ptr;
    if(![field.destination isKindOfClass:WBTerminal.class])return;
    if(field.terminalFill && wbPackedColor(field.terminalFill)==rgb)return;
    field.terminalFill=wbRGB(rgb);
    field.backgroundColor=field.terminalFill;
}
void wb_terminal_find_seed(void *ptr,const char *needle){
    [(__bridge WBSearch *)ptr seedNeedle:[NSString stringWithUTF8String:needle]];
}
// The native view covers the inside edge of the GPUI focus ring.
void wb_preview_find_ring(void *ptr,uint32_t rgba){
    WBSearch *field=(__bridge WBSearch *)ptr;
    if(field.previewRing==rgba)return;
    field.previewRing=rgba;
    field.wantsLayer=YES;
    field.layer.borderColor=[wbRGB(rgba>>8) colorWithAlphaComponent:(rgba&255)/255.].CGColor;
    field.layer.borderWidth=rgba?1.5:0;
}
void wb_select_find_text(void *ptr){
    WBSearch *field=(__bridge WBSearch *)ptr;
    if((![field.destination isKindOfClass:WBTerminal.class] &&
        ![field.destination isKindOfClass:WKWebView.class]) || field.input.hasMarkedText ||
       field.window.firstResponder==field.input || !field.stringValue.length)return;
    [field.input setSelectedRange:NSMakeRange(0,field.stringValue.length)];
    [field.input scrollRangeToVisible:NSMakeRange(0,0)];
}
bool wb_search_ended(void *bar){
    NSView *dest=[(__bridge WBSearch *)bar destination];
    return [dest isKindOfClass:WBTerminal.class] && ((WBTerminal *)dest).searchEnded;
}
bool wb_search_missed(void *bar) { return [(__bridge WBSearch *)bar missed]; }
void *wb_search(void) {
    WBSearch *s=[[WBSearch alloc] initWithFrame:NSMakeRect(0,0,300,24)];
    [NSNotificationCenter.defaultCenter addObserver:s selector:@selector(readNeedle:) name:NSApplicationDidBecomeActiveNotification object:NSApp];
    return (__bridge_retained void *)s;
}
void wb_preview_query(void *bar,void *output,void (*receive)(void *,const uint8_t *,size_t)) {
    WBSearch *field=(__bridge WBSearch *)bar;
    if(![field.destination isKindOfClass:WKWebView.class] || field.input.hasMarkedText) return;
    NSData *data=[field.stringValue dataUsingEncoding:NSUTF8StringEncoding];
    receive(output,data.bytes,data.length);
}
void wb_target(void *bar,void *target,const char *label,const char *query) {
    WBSearch *field=(__bridge WBSearch *)bar;
    wb_preview_find_ring(bar,0);
    WBTerminal *old=(WBTerminal *)field.destination;
    if([old isKindOfClass:WBTerminal.class] && old.surface){
        old.findResizeRows=0;
        old.searchTotal=old.searchSelected=-1;
        ghostty_surface_binding_action(old.surface,"end_search",10);
    }
    if([old isKindOfClass:WKWebView.class]) {
        WBPreview *handler=(WBPreview *)[(WKWebView *)old navigationDelegate];
        if(handler.searchField==field) handler.searchField=nil;
    }
    field.generation++;
    field.backwards=NO;
    field.matched=NO;
    field.missed=NO;
    field.lastTerminal=nil;
    field.destination=(__bridge NSView *)target;
    [field applyFont];
    if([field.destination isKindOfClass:WKWebView.class]) {
        WBPreview *handler=(WBPreview *)[(WKWebView *)field.destination navigationDelegate];
        handler.searchField=field;
    }
    if([field.destination isKindOfClass:WBTerminal.class]){
        WBTerminal *t=(WBTerminal *)field.destination;
        t.searchEnded=NO;
        t.searchTotal=t.searchSelected=-1;
    }
    field.placeholderAttributedString=[[NSAttributedString alloc] initWithString:[NSString stringWithUTF8String:label]];
    field.input.accessibilityLabel=field.placeholderAttributedString.string;
    field.stringValue=[field.destination isKindOfClass:WKWebView.class] ? [NSString stringWithUTF8String:query] : @"";
    if([field.destination isKindOfClass:WBTerminal.class]){
        if(*query)[field seedNeedle:[NSString stringWithUTF8String:query]];
        else [field readNeedle:nil];
    }else if(field.stringValue.length) [field scheduleSearch];
}
bool wb_search_focused(void *bar) {
    WBInput *field=(__bridge WBInput *)bar;
    return testing && field.window && field.window.firstResponder==field.input;
}
#ifdef WB_FIXTURES
bool wb_fixture_needle(void *ptr,const char *text){
    if(!testing)return false;
    WBSearch *field=(__bridge WBSearch *)ptr;
    NSString *needle=[NSString stringWithUTF8String:text];
    return [field.destination isKindOfClass:WBTerminal.class] &&
        [field.stringValue isEqual:needle] && [field.lastTerminal isEqual:needle];
}
bool wb_fixture_terminal_find(void *ptr,uint32_t stage){
    if(!testing)return false;
    WBSearch *field=(__bridge WBSearch *)ptr;
    NSPasteboard *board=wbTerminalFindBoard();
    NSString *seed=@"终端😀";
    if(stage==0){
        if([board.name isEqual:NSPasteboardNameFind] || [board.name isEqual:NSPasteboardNameGeneral])return false;
        [board clearContents];
        return [board setString:seed forType:NSPasteboardTypeString];
    }
    // Exercise the activation callback with a private find pasteboard only.
    if(stage==7){
        if(![field.destination isKindOfClass:WBTerminal.class] ||
           !((WBTerminal *)field.destination).parked || (field.window && !field.hiddenOrHasHiddenAncestor) ||
           [board.name isEqual:NSPasteboardNameFind] || [board.name isEqual:NSPasteboardNameGeneral])return false;
        NSString *old=[field.stringValue copy];
        [board clearContents];
        if(![board setString:seed forType:NSPasteboardTypeString] || [old isEqual:seed])return false;
        [field readNeedle:[NSNotification notificationWithName:NSApplicationDidBecomeActiveNotification object:NSApp]];
        return [old isEqual:field.stringValue] && [old isEqual:field.lastTerminal];
    }
    if(![field.destination isKindOfClass:WBTerminal.class] || !field.window || field.hiddenOrHasHiddenAncestor)return false;
    NSString *text=field.stringValue;
    NSString *current=[board stringForType:NSPasteboardTypeString];
    BOOL all=NSEqualRanges(field.input.selectedRange,NSMakeRange(0,text.length));
    switch(stage){
        case 1:return all && [seed isEqual:text] && [current isEqual:seed] &&
            [field.lastTerminal isEqual:seed] && !field.input.drawsBackground &&
            field.drawsBackground && field.contentView.drawsBackground &&
            field.terminalFill.alphaComponent==1 && [field.backgroundColor isEqual:field.terminalFill];
        case 2:{
            NSNotification *changed=[NSNotification notificationWithName:NSTextDidChangeNotification object:field.input];
            [field.input setMarkedText:@"pinyin" selectedRange:NSMakeRange(6,0) replacementRange:NSMakeRange(0,text.length)];
            [field textDidChange:changed];
            BOOL ignored=field.input.hasMarkedText && [[board stringForType:NSPasteboardTypeString] isEqual:seed];
            [field.input unmarkText];
            // Committing a marked string can deliver textDidChange synchronously.
            NSString *committed=field.lastTerminal;
            field.stringValue=@"中e\u0301";
            [field textDidChange:changed];
            BOOL deferred=[field.lastTerminal isEqual:committed] && ![field.lastTerminal isEqual:field.stringValue] && [[board stringForType:NSPasteboardTypeString] isEqual:field.stringValue];
            field.stringValue=@"长词📝";
            [field textDidChange:changed];
            BOOL immediate=[field.lastTerminal isEqual:field.stringValue];
            field.stringValue=@"终端";
            [field textDidChange:changed];
            BOOL replaced=[field.lastTerminal isEqual:@"长词📝"];
            fprintf(stderr,"Find pending marked=%d deferred=%d immediate=%d replaced=%d\n",ignored,deferred,immediate,replaced);
            return ignored && deferred && immediate && replaced;
        }
        case 3:return [field.lastTerminal isEqual:@"终端"] && [current isEqual:@"终端"] && [text isEqual:current];
        case 4:{
            [board clearContents];
            [board setString:seed forType:NSPasteboardTypeString];
            [field readNeedle:[NSNotification notificationWithName:NSApplicationDidBecomeActiveNotification object:NSApp]];
            return [field.stringValue isEqual:seed] && NSEqualRanges(field.input.selectedRange,NSMakeRange(0,seed.length));
        }
        case 5:
            field.stringValue=@"";
            [field textDidChange:[NSNotification notificationWithName:NSTextDidChangeNotification object:field.input]];
            return !field.stringValue.length && !field.lastTerminal.length && ![board stringForType:NSPasteboardTypeString].length;
        case 6:return [text containsString:seed] && [text isEqual:current] && [field.lastTerminal isEqual:current];
        case 8:
            if(!all || ![text isEqual:seed])return false;
            [field.input setSelectedRange:NSMakeRange(text.length,0)];
            return !field.input.selectedRange.length;
    }
    return false;
}
#endif
bool wb_check_find(void *bar,bool start) {
    WBSearch *field=(__bridge WBSearch *)bar;
    if(!testing || !field.destination) return false;
    if(start) {
        field.stringValue=@"终端";
        [field applyQuery];
    }
    return field.matched;
}
void wb_release(void *ptr) {
    NSView *view=(__bridge_transfer NSView *)ptr;
    if([view isKindOfClass:WBTerminal.class]) [(WBTerminal *)view shutdown];
}
void wb_show(void *ptr, bool visible) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    v.paneHidden=!visible;
    [v syncVisibility];
}
// Called only after Rust has authorized closing this project. Let AppKit
// finish delivering window events before GPUI removes the window handle.
bool wb_close_window(void *ptr) {
    NSView *gpuiView=(__bridge NSView *)ptr;
    NSWindow *window=gpuiView.window;
    if (!window) return false;
    dispatch_async(dispatch_get_main_queue(), ^{
        // Detaching a focused native child transfers focus to GPUI and queues
        // a ModifiersChanged callback. Run that transition before teardown.
        if(gpuiView.window!=window)return;
        [window makeFirstResponder:gpuiView];
        // GPUI removes the handle at the start of -close, but its resign-key
        // observer runs asynchronously. Resign while the handle is still live.
        [window orderOut:nil];
        dispatch_async(dispatch_get_main_queue(), ^{ [window close]; });
    });
    return true;
}
bool wb_pane_busy(void *ptr) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    return v.surface && ghostty_surface_needs_confirm_quit(v.surface);
}
bool wb_close_requested(void *ptr) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    return v.exited;
}
bool wb_exited(void *ptr) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    return v.exited || !v.surface || ghostty_surface_process_exited(v.surface);
}
bool wb_interrupt_service(void *ptr) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(v.locked || wb_exited(ptr)) return false;
    if(testing) fprintf(stderr,"M0 pid=%llu\n",(unsigned long long)ghostty_surface_foreground_pid(v.surface));
    const char action[]="text:\\x03";
    return ghostty_surface_binding_action(v.surface,action,sizeof(action)-1);
}
void wb_metrics(void *ptr, uint32_t *out) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface){memset(out,0,sizeof(uint32_t)*4);return;}
    ghostty_surface_size_s s=ghostty_surface_size(v.surface);
    out[0]=s.columns; out[1]=s.rows; out[2]=s.width_px; out[3]=s.height_px;
}
void wb_request_frame(void *ptr) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(testing && (v.window || v.fixtureWindow)) {
        // A fully covered window can stop receiving display-link callbacks.
        // Schedule an AppKit repaint outside the Rust entity update. Never
        // move first responder or change the visibility of a tested pane.
        __weak NSWindow *window=v.window ?: v.fixtureWindow;
        dispatch_async(dispatch_get_main_queue(), ^{
            for (NSView *child in window.contentView.subviews) {
                if (child.hidden) continue;
                [child.layer setNeedsDisplay];
                [child.layer displayIfNeeded];
            }
        });
    }
}
bool wb_ready(void *ptr) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    bool ready=v.window && !v.hiddenOrHasHiddenAncestor && v.window.firstResponder==v;
    if(!ready) wb_request_frame(ptr);
    return ready;
}
static NSString *screenText(WBTerminal *v) {
    ghostty_selection_s rect={
        .top_left={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_TOP_LEFT},
        .bottom_right={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_BOTTOM_RIGHT}
    };
    ghostty_text_s data={0};
    if(!v.surface || !ghostty_surface_read_text(v.surface,rect,&data)) return nil;
    NSString *s=[[NSString alloc] initWithBytes:data.text length:data.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(v.surface,&data);
    s=[s stringByTrimmingCharactersInSet:NSCharacterSet.newlineCharacterSet];
    if([s hasPrefix:@"Last login:"]) {
        NSRange r=[s rangeOfString:@"\n"];
        return r.location==NSNotFound?@"":[s substringFromIndex:NSMaxRange(r)];
    }
    return s;
}

#ifdef WB_FIXTURES
bool wb_probe(void *ptr, const char *positive,const char *negative, bool send) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.surface || !v.window) return false;
    if(send) {
        if(v.window.firstResponder!=v) {
            NSLog(@"M0 inactive %s responder=%@ hidden=%d key=%d",positive,v.window.firstResponder,v.hiddenOrHasHiddenAncestor,v.window.isKeyWindow);
            return false;
        }
        [v setMarkedText:@"pin" selectedRange:NSMakeRange(3,0) replacementRange:NSMakeRange(NSNotFound,0)];
        [v insertText:[NSString stringWithUTF8String:positive] replacementRange:NSMakeRange(NSNotFound,0)];
        NSEvent *enter=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:v.window.windowNumber context:nil characters:@"\r"
            charactersIgnoringModifiers:@"\r" isARepeat:NO keyCode:36];
        [v keyDown:enter];
        return !v.hasMarkedText;
    }
    ghostty_selection_s rect={
        .top_left={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_TOP_LEFT},
        .bottom_right={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_BOTTOM_RIGHT}
    };
    ghostty_text_s data={0};
    if(!ghostty_surface_read_text(v.surface,rect,&data)) return false;
    NSString *screen=[[NSString alloc] initWithBytes:data.text length:data.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(v.surface,&data);
    if(v.testReplay && ![screen containsString:v.testReplay]){
        NSRange start=[screen rangeOfString:@"WB-COMPOSE-"];
        NSString *suffix=start.location==NSNotFound?@"":[screen substringFromIndex:start.location];
        fprintf(stderr,"Replay screen suffix=%zu pairs=%zu breaks=%zu complete=%d\n",
            (size_t)suffix.length,(size_t)[suffix componentsSeparatedByString:@"中文"].count-1,
            (size_t)[suffix componentsSeparatedByString:@"\n"].count-1,[suffix containsString:@"-COMPLETE"]);
    }
    if(v.testReplay && [screen containsString:v.testReplay]){
        fprintf(stderr,"Composition local_replay=true groups=50 controls=true pty=true\n");
        v.testReplay=nil;
    }
    return screen && (!*positive || [screen containsString:[NSString stringWithUTF8String:positive]]) &&
        ![screen containsString:[NSString stringWithUTF8String:negative]];
}

bool wb_fixture_attached(void *ptr){
    NSView *v=(__bridge NSView *)ptr;
    if(testing)fprintf(stderr,"Panel attached=%d hidden=%d height=%.0f\n",v.window!=nil,v.hiddenOrHasHiddenAncestor,v.frame.size.height);
    return testing && v.window && !v.hiddenOrHasHiddenAncestor;
}
bool wb_fixture_terminal_equivalent(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing||!v.window)return false;
    NSEvent *e=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:NSEventModifierFlagCommand timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil characters:@"c" charactersIgnoringModifiers:@"c" isARepeat:NO keyCode:kVK_ANSI_C];
    return [v terminalEquivalent:e];
}
bool wb_chord(void *ptr,uint16_t code,uint8_t ascii){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing||!v.surface)return false;
    ghostty_input_key_s key={.action=GHOSTTY_ACTION_PRESS,.keycode=code,.mods=GHOSTTY_MODS_CTRL,.unshifted_codepoint=ascii};
    bool handled=ghostty_surface_key(v.surface,key);
    key.action=GHOSTTY_ACTION_RELEASE;
    ghostty_surface_key(v.surface,key);
    return handled;
}
bool wb_fixture_local_responder(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    return testing && v.window && v.window.visible && v.window.firstResponder==v &&
        !v.window.attachedSheet && !v.hiddenOrHasHiddenAncestor && v.surface && !v.hasMarkedText;
}
bool wb_fixture_key_target_ready(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(testing && getenv("WB_CATALOG_TEST") && !v.window.keyWindow) {
        fprintf(stderr,"Catalog AppKit app=%d key=%d any=%d visible=%d enabled=%d space=%d modal=%d responder=%d\n",
            NSApp.active, v.window.keyWindow, NSApp.keyWindow!=nil, v.window.visible,
            v.window.canBecomeKeyWindow, v.window.onActiveSpace, NSApp.modalWindow!=nil, wbFocused(v));
    }
    return testing && NSApp.active && v.window==NSApp.keyWindow && !NSApp.modalWindow &&
        !v.window.attachedSheet && v.surface && !v.hasMarkedText && wbFocused(v);
}
bool wb_fixture_option_table(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.surface || !wbFocused(v) || v.hasMarkedText || wb_terminal_key_context(ptr))return false;
    NSEvent *(^option)(NSEventType)=^NSEvent *(NSEventType type){
        return [NSEvent keyEventWithType:type location:NSZeroPoint modifierFlags:NSEventModifierFlagOption
            timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
            characters:@"∆" charactersIgnoringModifiers:@"j" isARepeat:NO keyCode:kVK_ANSI_J];
    };
    [v setMarkedText:@"pin" selectedRange:NSMakeRange(3,0) replacementRange:NSMakeRange(NSNotFound,0)];
    BOOL preserved=![v performKeyEquivalent:option(NSEventTypeKeyDown)] && v.hasMarkedText && !wb_terminal_key_context(ptr);
    [v unmarkText];
    BOOL bound=preserved && [v performKeyEquivalent:option(NSEventTypeKeyDown)];
    if(bound)[v keyUp:option(NSEventTypeKeyUp)];
    fprintf(stderr,"Keys option_bound=%d composition_preserved=%d\n",bound,preserved);
    return bound && wb_terminal_key_context(ptr);
}
bool wb_fixture_active_find(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    fprintf(stderr,"Find context active=%d key=%d ready=%d sequence=%d\n",NSApp.active,v.window.keyWindow,wb_ready(ptr),wb_terminal_key_context(ptr));
    if(!testing || !v.surface || !wbFocused(v))return false;
    NSEvent *(^event)(NSEventType)=^NSEvent *(NSEventType type){
        return [NSEvent keyEventWithType:type location:NSZeroPoint modifierFlags:NSEventModifierFlagCommand
            timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil
            characters:@"f" charactersIgnoringModifiers:@"f" isARepeat:NO keyCode:kVK_ANSI_F];
    };
    if(!wb_terminal_key_context(ptr))
        return wbActiveTerminalShortcut(event(NSEventTypeKeyDown),v.window);
    if(!NSApp.active || v.window!=NSApp.keyWindow || !wbCopyMonitor ||
       [v.commandPresses containsIndex:kVK_ANSI_F])return false;
    // Go through both production local monitors, including the matching
    // Command key release. No event is posted outside this application.
    [NSApp sendEvent:event(NSEventTypeKeyDown)];
    BOOL paired=[v.commandPresses containsIndex:kVK_ANSI_F];
    if(!paired || !wbFocused(v))return false;
    [NSApp sendEvent:event(NSEventTypeKeyUp)];
    BOOL released=![v.commandPresses containsIndex:kVK_ANSI_F];
    fprintf(stderr,"Find AppKit chord paired=%d released=%d\n",paired,released);
    return released;
}
#include "probes.inc"
uint64_t wb_fixture_pid(void *ptr) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    return testing && v.surface ? ghostty_surface_foreground_pid(v.surface) : 0;
}
#endif

#include <libproc.h>
#include <sys/proc.h>
void wb_restore_directory(void *ptr,bool reportedOnly,void *out,void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSString *path=v.reportedDirectory.isAbsolutePath?v.reportedDirectory:(reportedOnly?nil:v.startingDirectory);
    if(path.isAbsolutePath)receive(out,(const uint8_t *)path.UTF8String,[path lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
}
void wb_cwd(void *ptr, void *out, void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface)return;
    uint64_t pid=ghostty_surface_foreground_pid(v.surface);
    if(pid<=1 || pid>INT_MAX)return;
    struct proc_vnodepathinfo info={0};
    if(proc_pidinfo((int)pid,PROC_PIDVNODEPATHINFO,0,&info,sizeof(info))!=sizeof(info))return;
    if(pid!=ghostty_surface_foreground_pid(v.surface))return;
    const char *path=info.pvi_cdir.vip_path;
    size_t length=strnlen(path,sizeof(info.pvi_cdir.vip_path));
    if(length && length<sizeof(info.pvi_cdir.vip_path))receive(out,(const uint8_t *)path,length);
}
// For layout classification only. Unknown foreground groups must not
// invalidate a restored session while a shell is launching the CLI.
void wb_foreground_executable(void *ptr,void *out,void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface || wb_exited(ptr))return;
    uint64_t pid=ghostty_surface_foreground_pid(v.surface);
    if(pid<=1 || pid>INT_MAX)return;
    struct proc_bsdinfo info={0};
    if(proc_pidinfo((int)pid,PROC_PIDTBSDINFO,0,&info,sizeof(info))!=sizeof(info)
       ||info.pbi_pid!=pid || info.pbi_pgid!=pid || info.e_tpgid!=pid)return;
    char path[PROC_PIDPATHINFO_MAXSIZE];
    if(proc_pidpath((int)pid,path,sizeof(path))<=0 || ghostty_surface_foreground_pid(v.surface)!=pid)return;
    receive(out,(const uint8_t *)path,strnlen(path,sizeof(path)));
}
static bool wb_process(void *ptr,const char *path,uint64_t *identity) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if (!v.surface || v.locked || !path || wb_exited(ptr)) return false;
    uint64_t pid=ghostty_surface_foreground_pid(v.surface);
    char actual[PROC_PIDPATHINFO_MAXSIZE],resolved[PATH_MAX];
    if(pid<=1 || pid>INT_MAX || proc_pidpath((int)pid,actual,sizeof(actual))<=0 || !realpath(path,resolved)) return false;
    // The foreground group may have a login or npm launcher. Never
    // treat an arbitrary sibling in a pipeline as the terminal input owner.
    pid_t candidate=(pid_t)pid;
    bool wrapped=false;
    if(strcmp(actual,resolved)!=0){
        const char *name=strrchr(actual,'/');
        wrapped=name && !strcmp(name,"/node");
        if(!wrapped && strcmp(actual,"/usr/bin/login")!=0)return false;
        pid_t children[2]={0};
        int bytes=proc_listpids(PROC_PPID_ONLY,(uint32_t)pid,children,sizeof(children));
        if(bytes!=sizeof(pid_t) || children[0]<=1) return false;
        candidate=children[0];
        if(proc_pidpath(candidate,actual,sizeof(actual))<=0 || strcmp(actual,resolved))return false;
    }
    // A foreground group name alone cannot establish the exclusive input
    // owner. Reject a pipeline even if its first member is the selected CLI.
    pid_t members[3]={0};
    int size=proc_listpids(PROC_PGRP_ONLY,(uint32_t)pid,members,sizeof(members));
    if(candidate==(pid_t)pid){
        if(size!=sizeof(pid_t) || members[0]!=candidate)return false;
    }else if(size!=2*sizeof(pid_t) ||
        !((members[0]==(pid_t)pid && members[1]==candidate)||(members[1]==(pid_t)pid && members[0]==candidate)))return false;
    struct proc_bsdinfo info={0};
    if(proc_pidinfo(candidate,PROC_PIDTBSDINFO,0,&info,sizeof(info))!=sizeof(info) ||
        info.pbi_uid!=getuid() || info.pbi_pgid!=pid || info.e_tpgid!=pid ||
        info.pbi_pid!=(uint32_t)candidate || (candidate!=(pid_t)pid && info.pbi_ppid!=pid) ||
        (info.pbi_status!=SRUN && info.pbi_status!=SSLEEP))return false;
#ifdef WB_FIXTURES
    if(testing && wrapped)fprintf(stderr,"CLI npm group=%llu native=%d\n",pid,candidate);
#endif
    identity[0]=candidate;
    identity[1]=info.pbi_start_tvsec;
    identity[2]=info.pbi_start_tvusec;
    if(testing) fprintf(stderr,"CLI child=%d\n",candidate);
    return ghostty_surface_foreground_pid(v.surface)==pid && !wb_exited(ptr);
}
// A user-launched CLI may run behind an npm wrapper in this foreground
// job. Only use a unique match for restoration. Paste still requires the
// stricter direct wb_process check both at preview and at confirmation.
bool wb_observed_process(void *ptr,const char *path,uint64_t *identity){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface || !path || wb_exited(ptr))return false;
    uint64_t group=ghostty_surface_foreground_pid(v.surface);
    if(group<=1 || group>INT_MAX)return false;
    char expected[PATH_MAX];
    if(!realpath(path,expected))return false;
    pid_t members[65];
    int bytes=proc_listpids(PROC_PGRP_ONLY,(uint32_t)group,members,sizeof(members));
    if(bytes<=0 || (size_t)bytes>=sizeof(members))return false;
    bool found=false;
    for(size_t i=0;i<(size_t)bytes/sizeof(pid_t);i++){
        pid_t pid=members[i];
        char actual[PROC_PIDPATHINFO_MAXSIZE];
        if(pid<=1 || proc_pidpath(pid,actual,sizeof(actual))<=0 || strcmp(actual,expected))continue;
        struct proc_bsdinfo info={0};
        if(proc_pidinfo(pid,PROC_PIDTBSDINFO,0,&info,sizeof(info))!=sizeof(info) ||
           info.pbi_uid!=getuid() || info.pbi_pgid!=group || info.e_tpgid!=group ||
           info.pbi_pid!=(uint32_t)pid || found)return false;
        identity[0]=pid;
        identity[1]=info.pbi_start_tvsec;
        identity[2]=info.pbi_start_tvusec;
        found=true;
    }
    return found && ghostty_surface_foreground_pid(v.surface)==group && !wb_exited(ptr);
}
bool wb_verified(void *ptr,const char *path) {
    uint64_t identity[3];
    return wb_process(ptr,path,identity);
}
bool wb_draft_target(void *ptr,const char *path,uint64_t *identity) {
    return wb_process(ptr,path,identity);
}
bool wb_insert(void *ptr,const char *path,const uint64_t *expected,const char *text,size_t length) {
    uint64_t now[3];
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!wb_process(ptr,path,now) || memcmp(now,expected,sizeof(now))) return false;
    return ghostty_surface_try_paste_text(v.surface,text,length);
}
void wb_footer(void *ptr,void *out,void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface)return;
    ghostty_surface_size_s size=ghostty_surface_size(v.surface);
    // Usually the bottom eight physical rows cover six complete logical
    // lines. Blank space or wrapping can put a short prompt near the top.
    // Only then fall back to the viewport. Never read scrollback.
    uint32_t y=size.rows>8 ? size.rows-8 : 0;
    for(;;y=0) {
        ghostty_selection_s range={
            .top_left={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_EXACT,.x=0,.y=y},
            .bottom_right={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_BOTTOM_RIGHT}
        };
        ghostty_text_s data={0};
        if(!ghostty_surface_read_text(v.surface,range,&data)){
            if(y)continue;
            return;
        }
        const uint8_t *s=(const uint8_t *)data.text;
        size_t end=data.text_len;
        while(end && (s[end-1]=='\n' || s[end-1]=='\r')) --end;
        size_t start=end, lines=0;
        while(start && end-start<=65536){
            if(s[start-1]=='\n' && ++lines==6)break;
            --start;
        }
        bool complete=!y || lines==6 || end-start>65536;
        if(complete && end>start && end-start<=65536)receive(out,s+start,end-start);
        ghostty_surface_free_text(v.surface,&data);
        if(complete)return;
    }
}
bool wb_codex_visible(void *ptr) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.surface) return false;
    NSString *s=screenText(v);
    if(testing) fprintf(stderr,"CLI chars=%lu codex=%d sign=%d trust=%d\n",(unsigned long)s.length,[s localizedCaseInsensitiveContainsString:@"codex"],[s localizedCaseInsensitiveContainsString:@"sign in"],[s localizedCaseInsensitiveContainsString:@"trust"]);
    return s && [s localizedCaseInsensitiveContainsString:@"codex"] &&
        ([s localizedCaseInsensitiveContainsString:@"sign in"] || [s containsString:@"ChatGPT"] ||
         [s localizedCaseInsensitiveContainsString:@"trust"] || [s containsString:@"OpenAI"]);
}
bool wb_copy(const char *text) {
    NSPasteboard *pb=testing ? [NSPasteboard pasteboardWithUniqueName] : NSPasteboard.generalPasteboard;
    NSString *s=[NSString stringWithUTF8String:text];
    if(!s.length) return false;
    [pb clearContents];
    BOOL ok=[pb setString:s forType:NSPasteboardTypeString];
    if(testing){
        ok=ok && [[pb stringForType:NSPasteboardTypeString] isEqual:s];
        [pb releaseGlobally];
    }
    return ok;
}
double wb_scroll_offset(void *ptr) {
    NSScrollView *view=(__bridge NSScrollView *)ptr;
    return view.contentView.bounds.origin.y;
}
void wb_restore_position(void *ptr,size_t start,size_t end,double offset) {
    NSScrollView *view=(__bridge NSScrollView *)ptr;
    NSTextView *text=view.documentView;
    NSString *value=text.string;
    start=MIN(start,value.length);
    end=MIN(MAX(start,end),value.length);
    NSRange range=NSMakeRange(start,end-start);
    if(start<value.length) {
        if(range.length) range=[value rangeOfComposedCharacterSequencesForRange:range];
        else range.location=[value rangeOfComposedCharacterSequenceAtIndex:start].location;
    }
    text.selectedRange=range;
    if(!isfinite(offset) || offset<0) return;
    [view layoutSubtreeIfNeeded];
    NSRect bounds=view.contentView.bounds;
    bounds.origin.y=MIN(offset,value.length*MAX(16,text.font.pointSize)*2);
    [text.layoutManager ensureLayoutForBoundingRect:bounds inTextContainer:text.textContainer];
    [view.contentView scrollToPoint:[view.contentView constrainBoundsRect:bounds].origin];
    [view reflectScrolledClipView:view.contentView];
}
bool wb_selection(void *ptr,size_t *range) {
    NSScrollView *view=(__bridge NSScrollView *)ptr;
    NSTextView *text=view.documentView;
    NSRange r=text.selectedRange;
    if (r.location==NSNotFound || NSMaxRange(r)>text.string.length) return false;
    range[0]=r.location;
    range[1]=NSMaxRange(r);
    return true;
}
bool wb_lines(void *ptr,uint32_t *lines) {
    NSScrollView *view=(__bridge NSScrollView *)ptr;
    NSTextView *text=view.documentView;
    NSRange r=text.selectedRange;
    if(!r.length || NSMaxRange(r)>text.string.length) return false;
    lines[0]=1;
    lines[1]=1;
    for(NSUInteger i=0;i<NSMaxRange(r)-1;i++) {
        if([text.string characterAtIndex:i]=='\n'){
            if(i<r.location) lines[0]++;
            lines[1]++;
        }
    }
    return true;
}

bool wb_interrupt_test(void *ptr,const char *path) {
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !wb_verified(ptr,path)) return false;
    ghostty_input_key_s key={.action=GHOSTTY_ACTION_PRESS,.keycode=8,.mods=GHOSTTY_MODS_CTRL,.unshifted_codepoint='c'};
    ghostty_surface_key(v.surface,key);
    key.action=GHOSTTY_ACTION_RELEASE;
    ghostty_surface_key(v.surface,key);
    return true;
}

bool wb_scroll_test(void *ptr,bool top){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
#ifdef WB_FIXTURES
    if(testing && v.surface){
        WBScrollOverlay *scroll=v.scrollOverlay;
        ghostty_action_scrollbar_s state=v.scrollState;
        fprintf(stderr,"Scrollbar active=%d top_request=%d offset=%llu total=%llu len=%llu knob=%.3f cell=%.1f\n",scroll!=nil&&!scroll.hidden,top,state.offset,state.total,state.len,scroll.verticalScroller.doubleValue,scroll.cell);
        if(!scroll || scroll.hidden || !scroll.hasVerticalScroller || scroll.cell<=0 || state.total<=state.len)return false;
        if(top){
            if(state.offset!=state.total-state.len || scroll.verticalScroller.doubleValue<0.99)return false;
            NSSize before=scroll.contentSize;
            [scroll setScrollerStyle:NSScrollerStyleLegacy];
            [scroll layoutSubtreeIfNeeded];
            if(!NSEqualSizes(before,scroll.contentSize)||scroll.scrollerStyle!=NSScrollerStyleOverlay)return false;
            [scroll flashScrollers];
            NSScroller *bar=scroll.verticalScroller;
            NSRect knob=[bar rectForPart:NSScrollerKnob];
            NSRect slot=[bar rectForPart:NSScrollerKnobSlot];
            NSPoint from=NSMakePoint(NSMidX(knob),NSMidY(knob));
            NSPoint to=NSMakePoint(NSMidX(knob),bar.flipped?NSMinY(slot):NSMaxY(slot));
            fprintf(stderr,"Scrollbar drag knob=%s slot=%s flipped=%d\n",
                NSStringFromRect(knob).UTF8String,NSStringFromRect(slot).UTF8String,bar.flipped);
            NSPoint start=[bar convertPoint:from toView:nil],end=[bar convertPoint:to toView:nil];
            // NSScroller's testPart: accepts window coordinates, unlike
            // rectForPart:, which returns a rect in the scroller's own bounds.
            NSScrollerPart part=[bar testPart:start];
            fprintf(stderr,"Scrollbar drag part=%ld start=%s end=%s\n",(long)part,NSStringFromPoint(start).UTF8String,NSStringFromPoint(end).UTF8String);
            if(NSIsEmptyRect(knob)||NSHeight(slot)<=NSHeight(knob)||part!=NSScrollerKnob)return false;
            NSTimeInterval t=NSProcessInfo.processInfo.systemUptime;
            for(int i=4;i>=0;i--){
                CGFloat progress=MIN(1,i/3.0);
                NSPoint pt=NSMakePoint(start.x,start.y+(end.y-start.y)*progress);
                NSEventType type=i==0?NSEventTypeLeftMouseDown:i==4?NSEventTypeLeftMouseUp:NSEventTypeLeftMouseDragged;
                NSEvent *event=[NSEvent mouseEventWithType:type location:pt modifierFlags:0
                    timestamp:t-0.25+0.05*i windowNumber:v.window.windowNumber context:nil
                    eventNumber:40+i clickCount:1 pressure:i==4?0:1];
                if(i)[NSApp postEvent:event atStart:YES];else [bar mouseDown:event];
            }
            fprintf(stderr,"Scrollbar drag end=%llu live=%d\n",scroll.lastRow,scroll.dragging);
            return !scroll.dragging;
        }
        if(state.offset!=0 || scroll.verticalScroller.doubleValue>0.01)return false;
        fprintf(stderr,"Scrollbar overlay=true knob=true row=true drag=true style=true\n");
    }
#endif
    const char *command=top?"scroll_to_top":"scroll_to_bottom";
    return testing && v.surface && ghostty_surface_binding_action(v.surface,command,strlen(command));
}
#include "files.inc"
#include "file_prompt.inc"
#ifdef WB_FIXTURES
#include "screenshots.inc"
#ifdef WB_STARTUP_METRICS
#include "echo_metrics.inc"
#include "search_metrics.inc"
#include "idle_metrics.inc"
#endif
#endif

bool wb_macos_14_or_later(void){
    if(@available(macOS 14.0,*))return true;
    return false;
}
void wb_build(bool version,void *context,void (*receive)(void *,const uint8_t *,size_t)){
    @autoreleasepool {
        NSDictionary *info=NSBundle.mainBundle.infoDictionary;
        NSString *value=info[version?@"CFBundleShortVersionString":@"CFBundleVersion"];
        NSString *commit=info[@"BASICRCommit"];
        if(!version && value.length && commit.length>=8){
            value=[NSString stringWithFormat:@"%@ · %@%@",value,[commit substringToIndex:8],
                [info[@"BASICRModified"] boolValue]?@"+":@""];
        }
        NSData *bytes=[value dataUsingEncoding:NSUTF8StringEncoding];
        if(bytes.length)receive(context,bytes.bytes,bytes.length);
    }
}
// A key equivalent can dispatch without opening Edit. Recheck the actual
// responder at invocation, including changes since the menu was validated.
#include "project_undo.inc"
static NSUndoManager *wbResponderHistory(NSWindow *window){
    NSResponder *responder=window.firstResponder;
    if([responder isKindOfClass:NSTextView.class]){
        NSTextView *editor=(NSTextView *)responder;
        if(!editor.editable || editor.hasMarkedText || editor.hiddenOrHasHiddenAncestor ||
           window.attachedSheet)return nil;
    }
    return responder.undoManager;
}
void wb_undo(bool redo){
    NSUndoManager *manager=redo?wbReopenedHistory(NSApp.keyWindow):nil;
    if(!manager.canRedo)manager=wbResponderHistory(NSApp.keyWindow);
    if(redo && manager.canRedo)[manager redo];
    if(!redo && manager.canUndo)[manager undo];
}
#ifdef WB_FIXTURES
bool wb_fixture_editor_history(void *ptr,bool redo) {
    if(!testing || !ptr)return false;
    WBSourceView *text=wb_source(ptr);
    if(!text.window || text.hiddenOrHasHiddenAncestor || text.hasMarkedText || !text.editable)return false;
    NSUndoManager *manager=text.undoManager;
    if(!manager || (redo ? !manager.canRedo : !manager.canUndo))return false;
    if(NSApp.active){
        if(NSApp.keyWindow!=text.window || text.window.firstResponder!=text)return false;
        fprintf(stderr,"Merge history route=key-window redo=%d\n",redo);
        wb_undo(redo);
    } else {
        // The background test checks the editor's own history only.
        // Never use NSApp.keyWindow to address another window.
        fprintf(stderr,"Merge history route=editor redo=%d\n",redo);
        if(redo)[manager redo]; else [manager undo];
    }
    return true;
}
#endif
bool wb_zoom(void *ptr,int8_t delta){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    const char *command=delta>0?"increase_font_size:1":delta<0?"decrease_font_size:1":"reset_font_size";
    return v.surface && ghostty_surface_binding_action(v.surface,command,strlen(command));
}
#include "icons.inc"
#include "history.inc"
#include "shortcut.inc"

#include "titles.inc"
#include "tab_style.inc"
#include "menu.inc"
#include "events.inc"

#include "scripting.inc"
#include "script_input.inc"

#include "script_windows.inc"
#include "intents.inc"

#ifdef WB_FIXTURES
#include <mach/mach.h>
uint64_t wb_memory_sample(void){
    task_vm_info_data_t info = {0};
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    if (!testing || task_info(mach_task_self(),TASK_VM_INFO,(task_info_t)&info,&count)!=KERN_SUCCESS) return 0;
    return info.phys_footprint;
}
bool wb_markdown_rendered(void *ptr){
    WKWebView *web = (__bridge WKWebView *)ptr;
    WBPreview *preview = (WBPreview *)web.navigationDelegate;
    return testing && web.window && [web.URL.scheme isEqual:@"wb-preview"] && !web.loading &&
           preview.loaded && [web.URL.host isEqual:preview.host] && !preview.failure;
}
#endif

#ifdef WB_FIXTURES
bool wb_fixture_opaque(void *ptr,bool expected){
    NSWindow *w=[(__bridge NSView *)ptr window];
    return testing && w && w.opaque==expected;
}
bool wb_fixture_theme(void *ptr,int tag){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!testing || !window || (int)wbThemeOverride!=tag)return false;
    NSAppearance *expected=wbWindowStyle();
    return expected ? [window.appearance.name isEqual:expected.name] && [NSApp.appearance.name isEqual:expected.name] : !window.appearance && !NSApp.appearance;
}
#endif
#ifdef WB_FIXTURES
bool wb_fixture_accessible(void *ptr,uint32_t stage){
    return [(__bridge WBTerminal *)ptr wbCheckAccessible:stage];
}
#endif
#include "window_preferences.inc"
