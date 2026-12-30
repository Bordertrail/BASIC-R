// NSApp and the responder chain are authoritative. A non-key window can
// retain its first responder even while a different terminal owns input.
#import <Carbon/Carbon.h>
#include "shield.inc"
extern void wb_reconcile_input(bool active,bool scoped);
extern void wb_global_input(bool value);
extern bool wb_input_preference(void);
static bool wbAutoSecure=true;
static NSMutableArray *wbInputObservers;
static void wbSecureRefresh(void){
    NSResponder *responder=NSApp.keyWindow.firstResponder;
    bool scoped=wbAutoSecure && [responder isKindOfClass:WBTerminal.class] &&
        [(WBTerminal *)responder passwordInput] && [(WBTerminal *)responder surface];
    wb_reconcile_input(NSApp.active,scoped);
    wbRefreshShield();
}
static void wbSecureConfig(ghostty_config_t cfg){
    static const char key[]="macos-auto-secure-input";
    ghostty_config_get(cfg,&wbAutoSecure,key,sizeof(key)-1);
    const char *indication="macos-secure-input-indication";
    ghostty_config_get(cfg,&wbShowSecure,indication,strlen(indication));
    if(wbInputObservers)wbSecureRefresh();
}
static void wbSecureStart(void){
    wbInputObservers=[NSMutableArray array];
    NSNotificationCenter *center=NSNotificationCenter.defaultCenter;
    for(NSString *name in @[NSApplicationDidBecomeActiveNotification,NSApplicationWillResignActiveNotification,
        NSWindowDidBecomeKeyNotification,NSWindowDidResignKeyNotification,NSApplicationWillTerminateNotification]){
        [wbInputObservers addObject:[center addObserverForName:name object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n){
            if([n.name isEqual:NSApplicationWillResignActiveNotification] || [n.name isEqual:NSApplicationWillTerminateNotification])
                {wb_reconcile_input(false,false);wbShowShield(nil);}
            else wbSecureRefresh();
        }]];
    }
    wb_global_input(!testing && [NSUserDefaults.standardUserDefaults boolForKey:@"SecureInput"]);
    wbSecureRefresh();
}
static void wbSecureStop(void){
    for(id token in wbInputObservers)[NSNotificationCenter.defaultCenter removeObserver:token];
    wbInputObservers=nil;
    wbShowShield(nil);
    wb_reconcile_input(false,false);
}
bool wb_change_input(bool on){
    if(testing)return true;
    return (on?EnableSecureEventInput():DisableSecureEventInput())==noErr;
}
void wb_choose_input(bool value){
    wb_global_input(value);
    if(!testing && [NSBundle.mainBundle.bundleIdentifier isEqual:@"dev.rustworkbench.app"])
        [NSUserDefaults.standardUserDefaults setBool:value forKey:@"SecureInput"];
    wbSecureRefresh();
}
static bool wbSecureAction(ghostty_target_s target,ghostty_action_secure_input_e mode){
    WBTerminal *v=nil;
    if(target.tag==GHOSTTY_TARGET_SURFACE && target.target.surface)
        v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
    else if(target.tag!=GHOSTTY_TARGET_APP)return false;
    if(target.tag==GHOSTTY_TARGET_SURFACE && !v)return false;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!wbInputObservers)return;
        bool before=v?v.passwordInput:wb_input_preference();
        bool after=mode==GHOSTTY_SECURE_INPUT_TOGGLE?!before:mode==GHOSTTY_SECURE_INPUT_ON;
        if(v){
            if(!v.surface)return;
            if(after)wbForgetOverviewFrame(v);
            v.passwordInput=after;
            wbSecureRefresh();
        }else wb_choose_input(after);
    });
    return true;
}
bool wb_password_input(void *ptr){return [(__bridge WBTerminal *)ptr passwordInput];}
