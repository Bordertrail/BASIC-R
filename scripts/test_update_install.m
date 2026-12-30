// Compile only into the disposable Sparkle host, never the installed product.
#import <AppKit/AppKit.h>
static NSWindow *wbQuick;
static const bool testing=false;
static unsigned wakeups;
static void wbWakeActions(void){wakeups++;}
#include "../native/updates.inc"

int main(void) {
    @autoreleasepool {
        (void)wbRestoreUpdateAccessory; // This test host has no title bar.
        NSBundle *bundle=NSBundle.mainBundle;
        NSString *idString=bundle.bundleIdentifier;
        NSString *folder=bundle.bundlePath.stringByDeletingLastPathComponent;
        NSString *owner=[NSString stringWithContentsOfFile:[folder stringByAppendingPathComponent:@"owner"]
            encoding:NSUTF8StringEncoding error:nil];
        if(![idString hasPrefix:@"dev.rustworkbench.qa."] || ![idString isEqual:owner] ||
           ![folder.lastPathComponent hasPrefix:@"wb-upgrade-"] ||
           ![bundle.bundlePath.lastPathComponent isEqual:@"UpdateTest.app"])return 2;
        NSString *version=[bundle objectForInfoDictionaryKey:@"CFBundleVersion"];
        if([version isEqual:@"2"]){
            NSString *receipt=[folder stringByAppendingPathComponent:@"relaunched"];
            return [idString writeToFile:receipt atomically:YES encoding:NSUTF8StringEncoding error:nil]?0:3;
        }
        NSString *feed=[bundle objectForInfoDictionaryKey:@"SUFeedURL"];
        if(![version isEqual:@"1"] || ![feed hasPrefix:@"http://127.0.0.1:"])return 4;
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        dispatch_async(dispatch_get_main_queue(),^{
            if(wb_check_updates(false,false))exit(5);
            __block uint64_t last=0;
            __block BOOL began=NO,ready=NO,retry=NO;
            __block uint64_t cancelled=0;
            __block double progress=-1;
            [NSTimer scheduledTimerWithTimeInterval:.01 repeats:YES block:^(NSTimer *timer){
                if(retry){
                    if(wbUpdater.sessionInProgress || !wbUpdater.canCheckForUpdates)return;
                    if(wbDriver.phase!=0 || wb_update_reply(cancelled,SPUUserUpdateChoiceDismiss))exit(11);
                    if(![[NSBundle.mainBundle objectForInfoDictionaryKey:@"CFBundleVersion"] isEqual:@"1"])exit(12);
                    retry=NO;
                    began=NO;
                    progress=-1;
                    fprintf(stderr,"Cancelled download ended, retrying from version 1\n");
                    if(wb_check_updates(false,false))exit(13);
                    return;
                }
                if(wbDriver.phase==6 && wbDriver.progress>progress){
                    progress=wbDriver.progress;
                    if(began && !cancelled && progress>=.1 && progress<1){
                        cancelled=wbDriver.ticket;
                        fprintf(stderr,"Cancel at progress=%.2f\n",progress);
                        if(!wb_update_reply(cancelled,SPUUserUpdateChoiceDismiss))exit(14);
                        retry=YES;
                        return;
                    }
                }
                if(wbDriver.ticket==last)return;
                if(!wakeups)exit(15);
                last=wbDriver.ticket;
                fprintf(stderr,"Sparkle test phase=%ld ticket=%llu detail=%s\n",wbDriver.phase,last,
                    wbDriver.detail.UTF8String ?: "");
                switch(wbDriver.phase){
                    case 3:
                        if(began || ![wbDriver.detail isEqual:@"2"] || !wbDriver.size.length)exit(6);
                        began=YES;
                        if(!wb_update_reply(last,SPUUserUpdateChoiceInstall))exit(7);
                        break;
                    case 8:
                        if(!began || !cancelled || ready || progress<=0 ||
                           wb_update_reply(cancelled,SPUUserUpdateChoiceDismiss))exit(8);
                        ready=YES;
                        fprintf(stderr,"Signed update ready progress=%.2f\n",progress);
                        if(!wb_update_reply(last,SPUUserUpdateChoiceInstall))exit(9);
                        break;
                    case 4: case 5: exit(10);
                }
            }];
        });
        [NSApp run];
        return 0;
    }
}
