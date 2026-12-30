// Launch a fresh test-only bundle. The optional appcast test is loopback only.
#import <AppKit/AppKit.h>
static NSWindow *wbQuick;
static const bool testing=false;
static unsigned wakeups;
static void wbWakeActions(void){wakeups++;}
#include "../native/updates.inc"

static void drain(void){
    // Use a main queue barrier; initial system symbol and font lookup
    // can take longer than one timer interval on a cold process.
    __block BOOL completed=NO;
    dispatch_async(dispatch_get_main_queue(),^{completed=YES;});
    NSDate *limit=[NSDate dateWithTimeIntervalSinceNow:3.0];
    while(!completed && limit.timeIntervalSinceNow>0)
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    if(!completed)abort();
}

static int checkTitle(void){
    NSWindow *window=[[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,720,480)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskResizable
        backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed=NO;
    window.tabbingMode=NSWindowTabbingModeDisallowed;
    void *host=(__bridge void *)window.contentView;
    wb_update_button(host,1,"square.and.arrow.down","检查更新",1);
    drain();
    WBUpdateButton *button=objc_getAssociatedObject(window,&wbUpdateKey);
    if(!button || button.window!=window || !button.bar){
        fprintf(stderr,"button=%d attached=%d bar=%d\n",button!=nil,button.window==window,button.bar!=nil);
        return 7;
    }
    unsigned before=wakeups;
    [button pressed:nil];
    if(wakeups!=before+1)return 10;
    NSWindowStyleMask saved=window.styleMask;
    for(int pass=0;pass<3;pass++){
        window.styleMask=saved&~(NSWindowStyleMaskTitled|NSWindowStyleMaskResizable);
        drain();
        window.styleMask=saved;
        if(pass!=1)wbRestoreUpdateAccessory(window);
        if(pass!=0)wb_update_button(host,1,"square.and.arrow.down","检查更新",1);
        drain();
        BOOL attached=button.bar && [window.titlebarAccessoryViewControllers containsObject:button.bar]
                         && button.window==window && window.titlebarAccessoryViewControllers.count==1;
        fprintf(stderr,"style pass=%d attached=%d count=%lu\n",pass,attached,(unsigned long)window.titlebarAccessoryViewControllers.count);
        if(!attached)return 8;
    }
    wb_update_button(host,0,"","",0);
    drain();
    if(objc_getAssociatedObject(window,&wbUpdateKey) || window.titlebarAccessoryViewControllers.count)return 9;
    [window close];
    return 0;
}

static int checkFeeds(void){
    uint64_t previous=0;
    int request=0;
    for(NSNumber *tip in @[@NO,@YES,@NO,@YES,@NO,@YES,@NO]){
        request++;
        unsigned before=wakeups;
        NSString *key=tip.boolValue?@"WBTipFeedURL":@"SUFeedURL";
        NSString *feed=[NSBundle.mainBundle objectForInfoDictionaryKey:key];
        if(![feed hasPrefix:@"http://127.0.0.1:"] || wb_check_updates(false,tip.boolValue))return 20;
        if(!wbUpdater.sessionInProgress || wbPrepareUpdates(false,!tip.boolValue) ||
                ![wbDriver.feed isEqual:feed])return 21;
        NSDate *limit=[NSDate dateWithTimeIntervalSinceNow:8];
        while((wbDriver.phase==0 || wbDriver.phase==2) && limit.timeIntervalSinceNow>0)
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        fprintf(stderr,"feed=%s phase=%ld detail=%s busy=%d\n",key.UTF8String,wbDriver.phase,
            wbDriver.detail.UTF8String ?: "",wbUpdater.sessionInProgress);
        NSInteger expected=request==4 || request==5 ? 5 : request==6 ? 4 : 3;
        if(wbDriver.phase!=expected || wakeups==before)return 22;
        if(expected==3 && ![wbDriver.detail isEqual:tip.boolValue?@"2.2":@"2.1"])return 25;
        if(expected==5 && !wbDriver.detail.length)return 26;
        if(expected==4 && wbDriver.detail.length)return 27;
        if(previous && wb_update_reply(previous,SPUUserUpdateChoiceDismiss))return 28;
        uint64_t ticket=wbDriver.ticket;
        previous=ticket;
        if(!wb_update_reply(ticket,SPUUserUpdateChoiceDismiss) ||
                wb_update_reply(ticket,SPUUserUpdateChoiceDismiss))return 23;
        while(wbUpdater.sessionInProgress && limit.timeIntervalSinceNow>0)
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        if(wbUpdater.sessionInProgress || wbUpdater.automaticallyChecksForUpdates ||
                wbUpdater.automaticallyDownloadsUpdates)return 24;
    }
    return 0;
}

int main(int argc,const char **argv) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSBundle *app=NSBundle.mainBundle;
        NSString *identifier=app.bundleIdentifier;
        if(![identifier hasPrefix:@"dev.rustworkbench.test.updates."])return 2;
        NSUserDefaults *prefs=NSUserDefaults.standardUserDefaults;
        BOOL old=argc>1 && !strcmp(argv[1],"old");
        if(old){
            [prefs setBool:YES forKey:@"SUEnableAutomaticChecks"];
            [prefs setBool:YES forKey:@"SUAutomaticallyUpdate"];
        }
        int status=0;
        @try {
            if(argc==2 && !strcmp(argv[1],"loopback"))return checkFeeds();
            for(NSNumber *tip in @[@NO,@YES,@NO]){
                NSString *key=tip.boolValue?@"WBTipFeedURL":@"SUFeedURL";
                NSString *expected=[app objectForInfoDictionaryKey:key];
                int code=wbPrepareUpdates(false,tip.boolValue);
                if(!expected){
                    if(code!=2)status=3;
                    fprintf(stderr,"missing %s result=%d\n",key.UTF8String,code);
                    continue;
                }
                BOOL matches=[wbUpdater.feedURL.absoluteString isEqual:expected];
                fprintf(stderr,"prior=%d key=%s status=%d selected=%d checks=%d downloads=%d active=%d\n",
                        old,key.UTF8String,code,matches,wbUpdater.automaticallyChecksForUpdates,
                        wbUpdater.automaticallyDownloadsUpdates,wbUpdater.sessionInProgress);
                if(code || !matches || wbUpdater.automaticallyChecksForUpdates ||
                   wbUpdater.automaticallyDownloadsUpdates || wbUpdater.sessionInProgress)status=4;
            }
        } @finally {
            [prefs removePersistentDomainForName:identifier];
        }
        if(!status && old)status=checkTitle();
        return status;
    }
}
