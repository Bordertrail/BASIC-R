// Carbon delivers only explicitly registered shortcuts, never a stream of
// keyboard input. Reconstruct the configured trigger for Ghostty's dispatcher.
#import <Carbon/Carbon.h>

// Keep the order of chained bindings. Never retain Zig event pointers.
static unsigned char wbActions[64];
static unsigned wbHead, wbCount;
static void (*wbActionWakeup)(void);
void wb_set_action_wakeup(void (*wake)(void)) {
    @synchronized(WBTerminal.class){ wbActionWakeup=wake; }
}
static void wbWakeActions(void) {
    void (*wake)(void);
    @synchronized(WBTerminal.class){ wake=wbActionWakeup; }
    if(wake)wake();
}

// Only wake the owning window. The callback schedules a later GPUI update,
// never borrows a view or enters the application while AppKit is editing.
static char wbActivityKey;
@interface WBActivity : NSObject
@property(nonatomic,weak) NSView *view;
@property(nonatomic) void *context;
@property(nonatomic) void (*signal)(void *,uint8_t);
@end
@implementation WBActivity
- (void)dealloc { if(_signal)_signal(_context,2); }
- (void)changed:(NSNotification *)note {
    NSWindow *window=self.view.window;
    if(window && [note.object isKindOfClass:NSView.class] && ((NSView *)note.object).window==window)
        _signal(_context,0);
}
@end
static void wbWakeWindow(NSWindow *window) {
    WBActivity *activity=objc_getAssociatedObject(window,&wbActivityKey);
    if(activity)activity.signal(activity.context,1);
}
void wb_watch_activity(void *ptr,void *context,void (*signal)(void *,uint8_t)) {
    NSView *view=(__bridge NSView *)ptr;
    WBActivity *activity=[WBActivity new];
    activity.view=view;
    activity.context=context;
    activity.signal=signal;
    if(!view.window)return;
    objc_setAssociatedObject(view.window,&wbActivityKey,activity,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    for(NSNotificationName name in @[NSTextDidChangeNotification,NSTextViewDidChangeSelectionNotification,
                                   NSControlTextDidChangeNotification]) {
        [NSNotificationCenter.defaultCenter addObserver:activity selector:@selector(changed:) name:name object:nil];
    }
}
static bool wbQueueAction(ghostty_action_tag_e tag) {
    unsigned char code;
    switch(tag){
        case GHOSTTY_ACTION_TOGGLE_QUICK_TERMINAL: code=1;break;
        case GHOSTTY_ACTION_NEW_WINDOW: code=2;break;
        case GHOSTTY_ACTION_QUIT: code=3;break;
        case GHOSTTY_ACTION_CLOSE_ALL_WINDOWS: code=4;break;
        case GHOSTTY_ACTION_OPEN_CONFIG: code=5;break;
        case GHOSTTY_ACTION_RELOAD_CONFIG: code=6;break;
        case GHOSTTY_ACTION_UNDO: code=7;break;
        case GHOSTTY_ACTION_REDO: code=8;break;
        case GHOSTTY_ACTION_CHECK_FOR_UPDATES: code=9;break;
        default:return false;
    }
    @synchronized(WBTerminal.class){
        if(wbCount>=sizeof(wbActions))return false;
        wbActions[(wbHead+wbCount++)%sizeof(wbActions)]=code;
    }
    wbWakeActions();
    return true;
}
unsigned char wb_next_action(void){
    @synchronized(WBTerminal.class){
        if(!wbCount)return 0;
        unsigned char code=wbActions[wbHead];
        wbHead=(wbHead+1)%sizeof(wbActions);
        wbCount--;
        return code;
    }
}

typedef struct {
    EventHotKeyRef handle;
    UInt32 id;
    ghostty_input_key_s key;
} WBGlobalBinding;

static WBGlobalBinding *wbBindings;
static size_t wbBindingCount;
static EventHandlerRef wbGlobalHandler;
static UInt32 wbGlobalID;
static id wbLayoutObserver,wbWindowlessMonitor,wbAppActive,wbAppInactive;
static ghostty_input_mods_e mods(NSEvent *e);
static bool wbWindowlessKey(NSEvent *event){
    if(!engine || !wbBaseConfig || NSApp.mainWindow || NSApp.keyWindow || NSApp.modalWindow)return false;
    NSString *base=[event charactersByApplyingModifiers:0];
    ghostty_input_key_s input={
        .action=event.isARepeat?GHOSTTY_ACTION_REPEAT:GHOSTTY_ACTION_PRESS,
        .keycode=event.keyCode,.mods=mods(event),
        .unshifted_codepoint=base.length?[base characterAtIndex:0]:0,
        .text=event.characters.UTF8String ?: ""
    };
    return ghostty_config_key_is_binding(wbBaseConfig,input) && ghostty_app_key(engine,input);
}
#ifdef WB_FIXTURES
bool wb_fixture_windowless_ready(void){
    return testing && !NSApp.mainWindow && !NSApp.keyWindow && !NSApp.modalWindow;
}
bool wb_fixture_windowless(void){
    if(!testing)return false;
    NSEvent *event=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:NSEventModifierFlagCommand timestamp:NSProcessInfo.processInfo.systemUptime
        windowNumber:0 context:nil characters:@"n" charactersIgnoringModifiers:@"n" isARepeat:NO keyCode:kVK_ANSI_N];
    if(!engine)return false;
    // Drive only the isolated Ghostty runtime, never activate the desktop app.
    ghostty_app_set_focus(engine,false);
    bool blocked=!wbWindowlessKey(event);
    ghostty_app_set_focus(engine,true);
    bool matched=wbWindowlessKey(event);
    ghostty_app_set_focus(engine,NSApp.active);
    fprintf(stderr,"Dock inactive_rejected=%d active_matched=%d\n",blocked,matched);
    return blocked && matched;
}
#endif

static OSStatus wbGlobalEvent(EventHandlerCallRef next, EventRef event, void *context){
    EventHotKeyID id={0};
    if(!engine || GetEventParameter(event,kEventParamDirectObject,typeEventHotKeyID,NULL,sizeof(id),NULL,&id)!=noErr
        || id.signature!=0x5257474c)return eventNotHandledErr;
    for(size_t i=0;i<wbBindingCount;i++)if(wbBindings[i].id==id.id){
        ghostty_app_key(engine,wbBindings[i].key);
        return noErr;
    }
    return eventNotHandledErr;
}

static void wbClearBindings(void){
    for(size_t i=0;i<wbBindingCount;i++)if(wbBindings[i].handle)UnregisterEventHotKey(wbBindings[i].handle);
    free(wbBindings);
    wbBindings=NULL;
    wbBindingCount=0;
    if(wbGlobalHandler)RemoveEventHandler(wbGlobalHandler);
    wbGlobalHandler=NULL;
}

static int wbTranslateShortcut(uint32_t point){
    TISInputSourceRef source=TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
    if(!source)return -1;
    CFDataRef data=TISGetInputSourceProperty(source,kTISPropertyUnicodeKeyLayoutData);
    int code=-1;
    if(data){
        const UCKeyboardLayout *layout=(const UCKeyboardLayout *)CFDataGetBytePtr(data);
        for(UInt16 k=0;k<128;k++){
            UInt32 dead=0;UniChar chars[8];UniCharCount n=0;
            if(UCKeyTranslate(layout,k,kUCKeyActionDisplay,0,LMGetKbdType(),kUCKeyTranslateNoDeadKeysMask,&dead,8,&n,chars)==noErr
                && n==1 && chars[0]==point){code=k;break;}
        }
    }
    CFRelease(source);
    return code;
}

static void wbAddBinding(ghostty_input_trigger_s trigger,uint32_t physical){
    ghostty_input_key_s key={.action=GHOSTTY_ACTION_PRESS,.mods=trigger.mods,.keycode=physical};
    if(trigger.tag==GHOSTTY_TRIGGER_UNICODE){
        int code=wbTranslateShortcut(trigger.key.unicode);
        if(code<0)return;
        key.keycode=code;
        key.unshifted_codepoint=trigger.key.unicode;
    }else if(trigger.tag!=GHOSTTY_TRIGGER_PHYSICAL)return;
    UInt32 mask=(key.mods&GHOSTTY_MODS_CTRL?controlKey:0)|(key.mods&GHOSTTY_MODS_SUPER?cmdKey:0)
        |(key.mods&GHOSTTY_MODS_ALT?optionKey:0)|(key.mods&GHOSTTY_MODS_SHIFT?shiftKey:0);
    WBGlobalBinding *entries=realloc(wbBindings,(wbBindingCount+1)*sizeof(*entries));
    if(!entries)return;
    wbBindings=entries;
    EventHotKeyID id={0x5257474c,++wbGlobalID};
    EventHotKeyRef handle=NULL;
    bool registerKey=!testing;
#ifdef WB_FIXTURES
    // Exercise Carbon only with the test's dedicated four-modifier F19.
    if(testing && getenv("WB_RUNTIME_TEST") && key.keycode==kVK_F19 &&
       mask==(controlKey|cmdKey|optionKey|shiftKey))registerKey=true;
#endif
    if(registerKey){
        EventTargetRef target=GetEventDispatcherTarget();
        EventTypeSpec spec={kEventClassKeyboard,kEventHotKeyPressed};
        if(!wbGlobalHandler && InstallEventHandler(target,wbGlobalEvent,1,&spec,NULL,&wbGlobalHandler)!=noErr)return;
        OSStatus status=RegisterEventHotKey(key.keycode,mask,id,target,kEventHotKeyExclusive,&handle);
        if(status!=noErr){NSLog(@"BASIC-R global shortcut unavailable (%d)",(int)status);return;}
    }
    wbBindings[wbBindingCount++]=(WBGlobalBinding){handle,id.id,key};
}

static void wbSyncMenu(ghostty_config_t cfg);
static void wbConfigureBindings(ghostty_config_t cfg){
    wbSyncMenu(cfg);
    wbClearBindings();
    ghostty_config_global_shortcuts(cfg,wbAddBinding);
    // App bindings remain active with no key window or during a sheet.
    // Per-surface focus is handled separately by WBTerminal.
    if(engine && !wbAppActive){
        NSNotificationCenter *nc=NSNotificationCenter.defaultCenter;
        wbAppActive=[nc addObserverForName:NSApplicationDidBecomeActiveNotification object:NSApp queue:nil usingBlock:^(NSNotification *note){
            if(engine)ghostty_app_set_focus(engine,true);
        }];
        wbAppInactive=[nc addObserverForName:NSApplicationDidResignActiveNotification object:NSApp queue:nil usingBlock:^(NSNotification *note){
            if(engine)ghostty_app_set_focus(engine,false);
        }];
        ghostty_app_set_focus(engine,NSApp.active);
    }
    if(!testing && !wbWindowlessMonitor){
        wbWindowlessMonitor=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown
            handler:^NSEvent *(NSEvent *e){return wbWindowlessKey(e)?nil:e;}];
    }
    if(!testing && !wbLayoutObserver){
        wbLayoutObserver=[NSDistributedNotificationCenter.defaultCenter
            addObserverForName:(__bridge NSString *)kTISNotifySelectedKeyboardInputSourceChanged object:nil
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note){
                if(!engine)return;
                ghostty_app_keyboard_changed(engine);
                wbConfigureBindings(wbBaseConfig);
            }];
    }
}
// Dispatch coalesces bursts on the main queue. Configuration I/O and
// applying the validated settings stay on the Rust side.
static dispatch_source_t wbSignal;
static struct sigaction wbPrior;
static bool wbPendingReload;
bool wb_watch_reload(void){
    if(wbSignal)return true;
    struct sigaction action={0};
    action.sa_handler=SIG_IGN;
    sigemptyset(&action.sa_mask);
    if(sigaction(SIGUSR2,&action,&wbPrior)!=0)return false;
    wbSignal=dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL,SIGUSR2,0,dispatch_get_main_queue());
    if(!wbSignal){sigaction(SIGUSR2,&wbPrior,NULL);return false;}
    dispatch_source_set_event_handler(wbSignal,^{ if(wbSignal){wbPendingReload=true;wbWakeActions();} if(testing)fprintf(stderr,"Reload received SIGUSR2\n"); });
    dispatch_resume(wbSignal);
    return true;
}
bool wb_take_reload(void){
    bool result=wbPendingReload;
    wbPendingReload=false;
    return result;
}
static void wbStopBindings(void){
    if(wbSignal){
        dispatch_source_cancel(wbSignal);
        wbSignal=nil;
        wbPendingReload=false;
        sigaction(SIGUSR2,&wbPrior,NULL);
    }
    if(wbLayoutObserver)[NSDistributedNotificationCenter.defaultCenter removeObserver:wbLayoutObserver];
    wbLayoutObserver=nil;
    if(wbAppActive)[NSNotificationCenter.defaultCenter removeObserver:wbAppActive];
    if(wbAppInactive)[NSNotificationCenter.defaultCenter removeObserver:wbAppInactive];
    wbAppActive=wbAppInactive=nil;
    if(wbWindowlessMonitor)[NSEvent removeMonitor:wbWindowlessMonitor];
    wbWindowlessMonitor=nil;
    wbClearBindings();
}

#ifdef WB_FIXTURES
bool wb_fixture_signal(void){return testing && wbSignal && kill(getpid(),SIGUSR2)==0;}
bool wb_fixture_global(void){
    return testing && wbBindingCount==1 && !wbBindings[0].handle
        && wbBindings[0].key.keycode==kVK_ANSI_Grave
        && wbBindings[0].key.mods==(GHOSTTY_MODS_CTRL|GHOSTTY_MODS_SUPER)
        && ghostty_app_key(engine,wbBindings[0].key);
}
#endif
