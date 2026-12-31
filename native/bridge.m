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
#ifdef WB_FIXTURES
// Only the workspace benchmark starts these weak registries. Unlike
// wbTerminalViews, they observe object lifetime even after detachment.
static NSHashTable *wbBenchWindows, *wbBenchTerminals, *wbBenchPreviews;
static NSHashTable *wbBenchViews, *wbBenchLayers;
#endif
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
#include "terminal_lifecycle.inc"
#include "terminal_responder.inc"
#include "terminal_mouse.inc"
@end

#include "terminal_launch.inc"
#include "ruler.inc"
#include "caret.inc"
#include "source_view.inc"
static NSFont *wbInterfaceFont, *wbEditorFont,*wbPaletteFont,*wbTreeFont;
#include "input.inc"
#include "tooltip.inc"
#include "query.inc"
#include "search_preview.inc"
#include "fonts.inc"
#include "highlight.inc"
#include "editor_io.inc"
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
#ifdef WB_FIXTURES
    [wbBenchPreviews addObject:web];
#endif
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

#include "find_bar.inc"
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
    NSString *expected=[NSString stringWithUTF8String:positive];
    NSString *other=[NSString stringWithUTF8String:negative];
    bool matched=screen && (!*positive || [screen containsString:expected]) && ![screen containsString:other];
    if(!matched && getenv("WB_SPLIT_TEST") && [expected isEqual:@"LEFT"]){
        // Distinguish a marker that scrolled out of view from losing the
        // surface or switching to another PTY. Never log terminal contents.
        rect.top_left.tag=GHOSTTY_POINT_SCREEN;
        rect.bottom_right.tag=GHOSTTY_POINT_SCREEN;
        ghostty_text_s all={0};
        if(ghostty_surface_read_text(v.surface,rect,&all)){
            NSString *buffer=[[NSString alloc] initWithBytes:all.text length:all.text_len encoding:NSUTF8StringEncoding];
            ghostty_surface_free_text(v.surface,&all);
            fprintf(stderr,"Split origin viewport=%d buffer=%d foreign=%d\n",
                [screen containsString:expected],[buffer containsString:expected],[buffer containsString:other]);
        }
    }
    return matched;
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
uint64_t wb_memory_sample(size_t live[5]){
    task_vm_info_data_t info = {0};
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    if (!testing || !NSThread.isMainThread ||
        task_info(mach_task_self(),TASK_VM_INFO,(task_info_t)&info,&count)!=KERN_SUCCESS) return 0;
    if(!wbBenchWindows) {
        wbBenchWindows=[NSHashTable weakObjectsHashTable];
        wbBenchTerminals=[NSHashTable weakObjectsHashTable];
        wbBenchPreviews=[NSHashTable weakObjectsHashTable];
        wbBenchViews=[NSHashTable weakObjectsHashTable];
        wbBenchLayers=[NSHashTable weakObjectsHashTable];
    }
    // The weak table's count can include zeroed entries. Drop the temporary
    // strong references before returning to the run loop.
    @autoreleasepool {
        // A detached GPUIView can retain the renderer even after NSWindow
        // closes. Observe its backing layer separately from IOSurface memory.
        for(NSWindow *window in wbBenchWindows.allObjects){
            for(NSView *view in window.contentView.subviews){
                if(![view isKindOfClass:NSClassFromString(@"GPUIView")])continue;
                [wbBenchViews addObject:view];
                if(view.layer)[wbBenchLayers addObject:view.layer];
            }
        }
        live[0]=wbBenchWindows.allObjects.count;
        live[1]=wbBenchTerminals.allObjects.count;
        live[2]=wbBenchPreviews.allObjects.count;
        live[3]=wbBenchViews.allObjects.count;
        live[4]=wbBenchLayers.allObjects.count;
    }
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
