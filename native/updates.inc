// The bundled framework is loaded lazily. All driver callbacks and polling run
// on the main thread. Never invoke GPUI inside a Sparkle delegate callback.
#import <Sparkle/SPUUpdater.h>
#import <Sparkle/SPUUpdaterDelegate.h>
#import <Sparkle/SPUStandardUserDriver.h>
#import <Sparkle/SUAppcastItem.h>
#import <Sparkle/SUUpdatePermissionResponse.h>
#import <Sparkle/SPUUserUpdateState.h>

typedef void (^WBUpdateReply)(NSInteger);
@interface WBUpdates : NSObject <SPUUserDriver,SPUUpdaterDelegate>
@property(nonatomic,copy) NSString *feed;
@property(nonatomic) uint64_t ticket, revision, received, expected;
@property(nonatomic) NSInteger phase;
@property(nonatomic) double progress;
@property(nonatomic,copy) NSString *detail,*size,*date,*link;
@property(nonatomic,copy) WBUpdateReply reply;
@property(nonatomic,strong) SPUStandardUserDriver *standard;
@property(nonatomic) BOOL fallback;
@end

@implementation WBUpdates
- (NSString *)feedURLStringForUpdater:(SPUUpdater *)updater {
    return self.feed;
}
- (void)stage:(NSInteger)phase reply:(WBUpdateReply)reply {
    self.ticket++;
    self.revision++;
    self.phase=phase;
    self.reply=reply;
    self.detail=self.size=self.date=self.link=nil;
    self.expected=self.received=0;
    self.progress=-1;
    wbWakeActions();
}
- (void)showUpdatePermissionRequest:(SPUUpdatePermissionRequest *)request reply:(void (^)(SUUpdatePermissionResponse *))reply {
    if(self.fallback){[self.standard showUpdatePermissionRequest:request reply:reply];return;}
    [self stage:1 reply:^(NSInteger choice){
        reply([[NSClassFromString(@"SUUpdatePermissionResponse") alloc] initWithAutomaticUpdateChecks:choice==1 sendSystemProfile:NO]);
    }];
}
- (void)showUserInitiatedUpdateCheckWithCancellation:(void (^)(void))cancel {
    if(self.fallback){[self.standard showUserInitiatedUpdateCheckWithCancellation:cancel];return;}
    [self stage:2 reply:^(NSInteger unused){cancel();}];
}
- (void)showUpdateFoundWithAppcastItem:(SUAppcastItem *)item state:(SPUUserUpdateState *)state reply:(void (^)(SPUUserUpdateChoice))reply {
    if(self.fallback){[self.standard showUpdateFoundWithAppcastItem:item state:state reply:reply];return;}
    [self stage:item.informationOnlyUpdate?10:3 reply:^(NSInteger choice){reply((SPUUserUpdateChoice)choice);}];
    self.detail=item.displayVersionString;
    if(item.contentLength && item.contentLength<=INT64_MAX)
        self.size=[NSByteCountFormatter stringFromByteCount:item.contentLength countStyle:NSByteCountFormatterCountStyleFile];
    if(item.date) self.date=[NSDateFormatter localizedStringFromDate:item.date dateStyle:NSDateFormatterMediumStyle timeStyle:NSDateFormatterNoStyle];
    NSURL *notes=item.releaseNotesURL?:item.infoURL;
    if([notes.scheme.lowercaseString isEqual:@"https"] && notes.host.length) self.link=notes.absoluteString;
}
- (BOOL)updater:(SPUUpdater *)updater willInstallUpdateOnQuit:(SUAppcastItem *)item
        immediateInstallationBlock:(void (^)(void))install {
    if(self.fallback)return NO;
    [self stage:9 reply:^(NSInteger unused){install();}];
    self.detail=item.displayVersionString;
    if(item.date)self.date=[NSDateFormatter localizedStringFromDate:item.date dateStyle:NSDateFormatterMediumStyle timeStyle:NSDateFormatterNoStyle];
    return YES;
}
- (void)showUpdateReleaseNotesWithDownloadData:(SPUDownloadData *)data {
    if(self.fallback)[self.standard showUpdateReleaseNotesWithDownloadData:data];
}
- (void)showUpdateReleaseNotesFailedToDownloadWithError:(NSError *)error {
    if(self.fallback)[self.standard showUpdateReleaseNotesFailedToDownloadWithError:error];
}
- (void)showUpdateNotFoundWithError:(NSError *)error acknowledgement:(void (^)(void))ack {
    if(self.fallback){[self.standard showUpdateNotFoundWithError:error acknowledgement:ack];return;}
    [self stage:4 reply:^(NSInteger unused){ack();}];
}
- (void)showUpdaterError:(NSError *)error acknowledgement:(void (^)(void))ack {
    if(self.fallback){[self.standard showUpdaterError:error acknowledgement:ack];return;}
    [self stage:5 reply:^(NSInteger unused){ack();}];
    self.detail=error.localizedDescription;
}
- (void)showDownloadInitiatedWithCancellation:(void (^)(void))cancel {
    if(self.fallback){[self.standard showDownloadInitiatedWithCancellation:cancel];return;}
    [self stage:6 reply:^(NSInteger unused){cancel();}];
}
- (void)showDownloadDidReceiveExpectedContentLength:(uint64_t)length {
    if(self.fallback){[self.standard showDownloadDidReceiveExpectedContentLength:length];return;}
    if(self.phase!=6)return;
    self.received=0;
    self.expected=length;
    self.progress=length?0:-1;
    self.revision++;
}
- (void)showDownloadDidReceiveDataOfLength:(uint64_t)length {
    if(self.fallback){[self.standard showDownloadDidReceiveDataOfLength:length];return;}
    if(self.phase!=6 || !self.expected)return;
    self.received+=MIN(length,self.expected-self.received);
    self.progress=(double)self.received/self.expected;
    self.revision++;
}
- (void)showDownloadDidStartExtractingUpdate {
    if(self.fallback){[self.standard showDownloadDidStartExtractingUpdate];return;}
    [self stage:7 reply:nil];
    self.progress=0;
}
- (void)showExtractionReceivedProgress:(double)progress {
    if(self.fallback){[self.standard showExtractionReceivedProgress:progress];return;}
    if(self.phase!=7)return;
    self.progress=progress;
    self.revision++;
}
- (void)showReadyToInstallAndRelaunch:(void (^)(SPUUserUpdateChoice))reply {
    if(self.fallback){[self.standard showReadyToInstallAndRelaunch:reply];return;}
    [self stage:8 reply:^(NSInteger choice){reply((SPUUserUpdateChoice)choice);}];
}
- (void)showInstallingUpdateWithApplicationTerminated:(BOOL)terminated retryTerminatingApplication:(void (^)(void))retry {
    if(self.fallback){[self.standard showInstallingUpdateWithApplicationTerminated:terminated retryTerminatingApplication:retry];return;}
    [self stage:9 reply:^(NSInteger unused){retry();}];
}
- (void)showUpdateInstalledAndRelaunched:(BOOL)relaunched acknowledgement:(void (^)(void))ack {
    [self stage:0 reply:nil];
    [self.standard showUpdateInstalledAndRelaunched:relaunched acknowledgement:ack];
}
- (void)dismissUpdateInstallation {
    [self stage:0 reply:nil];
    [self.standard dismissUpdateInstallation];
}
- (void)showUpdateInFocus {
    if(self.fallback)[self.standard showUpdateInFocus];
    else self.revision++;
}
@end

static WBUpdates *wbDriver;
static SPUUpdater *wbUpdater;
static int wbPrepareUpdates(bool fallback,bool tip) {
    NSBundle *app=NSBundle.mainBundle;
    NSBundle *framework=[NSBundle bundleWithURL:[app.privateFrameworksURL URLByAppendingPathComponent:@"Sparkle.framework"]];
    Class controller=[framework classNamed:@"SPUUpdater"];
    Class standard=[framework classNamed:@"SPUStandardUserDriver"];
    if(!controller || !standard || ![framework classNamed:@"SUUpdatePermissionResponse"])return 1;
    NSString *feed=[app objectForInfoDictionaryKey:tip?@"WBTipFeedURL":@"SUFeedURL"];
    if(testing || !feed.length || ![app objectForInfoDictionaryKey:@"SUPublicEDKey"])return 2;
    if(!wbUpdater){
        wbDriver=[WBUpdates new];
        wbDriver.feed=feed;
        wbDriver.standard=[[standard alloc] initWithHostBundle:app delegate:nil];
        wbDriver.fallback=fallback;
        wbUpdater=[[controller alloc] initWithHostBundle:app applicationBundle:app userDriver:wbDriver delegate:wbDriver];
        // BASIC explicitly overrides saved Sparkle preferences when its
        // application bundle disables automatic checks. Apply before startup.
        if([[app objectForInfoDictionaryKey:@"SUEnableAutomaticChecks"] isEqual:@NO]){
            wbUpdater.automaticallyDownloadsUpdates=NO;
            wbUpdater.automaticallyChecksForUpdates=NO;
        }
        NSError *error=nil;
        if(!wbDriver.standard || ![wbUpdater startUpdater:&error]){wbUpdater=nil;return 1;}
    }
    if(wbUpdater.canCheckForUpdates && !wbUpdater.sessionInProgress){
        // The installed reference explicitly disables automatic checks.
        // Keep the chosen feed fixed for the lifetime of an update session.
        wbDriver.fallback=fallback;
        wbDriver.feed=feed;
    }
    return 0;
}
int wb_check_updates(bool fallback,bool tip) {
    int status=wbPrepareUpdates(fallback,tip);
    if(status)return status;
    if(wbUpdater.canCheckForUpdates){
        [wbUpdater checkForUpdates];
    }
    return 0;
}
typedef void (*WBUpdateRead)(void *,uint64_t,uint64_t,int,double,const char *,const char *,const char *,const char *);
void wb_update_read(uint64_t revision,void *ctx,WBUpdateRead read) {
    WBUpdates *d=wbDriver;
    if(d.revision!=revision)read(ctx,d.revision,d.ticket,(int)d.phase,d.progress,d.detail.UTF8String,d.size.UTF8String,d.date.UTF8String,d.link.UTF8String);
}
uint64_t wb_update_reply(uint64_t ticket,int choice){
    WBUpdateReply reply=wbDriver.reply;
    if(!reply || !ticket || wbDriver.ticket!=ticket)return false;
    [wbDriver stage:0 reply:nil];
    uint64_t revision=wbDriver.revision;
    reply(choice);
    return revision;
}

#ifdef WB_FIXTURES
static NSButton *wbFindRestartAction(NSView *view,NSString *title) {
    if([view isKindOfClass:NSButton.class] && [[(NSButton *)view title] isEqual:title])return (NSButton *)view;
    for(NSView *child in view.subviews){
        NSButton *item=wbFindRestartAction(child,title);
        if(item)return item;
    }
    return nil;
}
bool wb_fixture_restart_action(void *ptr,int action) {
    if(!testing || wbUpdater || !getenv("WB_DIAGNOSTICS_TEST"))return NO;
    NSWindow *host=[(__bridge NSView *)ptr window],*sheet=host.attachedSheet;
    if(!sheet || !sheet.visible)return NO;
    NSButton *now=wbFindRestartAction(sheet.contentView,wb_english()?@"Restart Now":@"立即重启");
    NSButton *later=wbFindRestartAction(sheet.contentView,wb_english()?@"Restart Later":@"稍后重启");
    if(!now.enabled || !later.enabled || ![later.keyEquivalent isEqual:@"\e"] ||
        !(now.cell==sheet.defaultButtonCell || [now.keyEquivalent isEqual:@"\r"])) {
        fprintf(stderr,"Update alert now=%d later=%d default=%d escape=%d\n",now.enabled,later.enabled,now.cell==sheet.defaultButtonCell,[later.keyEquivalent isEqual:@"\e"]);
        return NO;
    }
    dispatch_async(dispatch_get_main_queue(),^{
        if(sheet!=host.attachedSheet)return;
        if(action==2) {
            NSEvent *e=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:sheet.windowNumber
                context:nil characters:@"\e" charactersIgnoringModifiers:@"\e" isARepeat:NO keyCode:53];
            fprintf(stderr,"Update alert escape=%d\n",[sheet performKeyEquivalent:e]);
        } else {
            [action==0 ? now : later performClick:nil];
        }
    });
    return YES;
}
int wb_update_probe(int event){
    static int answer;
    if(!testing || wbUpdater)return -1;
    if(!wbDriver)wbDriver=[WBUpdates new];
    void (^done)(void)=^{answer++;};
    switch(event){
        case 0:return answer;
        case 1:[wbDriver showUpdatePermissionRequest:(id)[NSObject new] reply:^(SUUpdatePermissionResponse *response){
            answer=response && !response.sendSystemProfile?(response.automaticUpdateChecks?11:12):-1;
        }];break;
        case 2:[wbDriver showUserInitiatedUpdateCheckWithCancellation:done];break;
        case 3:[wbDriver stage:3 reply:^(NSInteger choice){answer=20+(int)choice;}];
            wbDriver.detail=@"0.1.1";
            wbDriver.size=@"20 MB";
            wbDriver.date=@"2026-12-26";
            break;
        case 4:[wbDriver showUpdateNotFoundWithError:[NSError errorWithDomain:@"Fixture" code:1 userInfo:nil] acknowledgement:done];break;
        case 5:[wbDriver showUpdaterError:[NSError errorWithDomain:@"Fixture" code:2 userInfo:nil] acknowledgement:done];break;
        case 6:[wbDriver showDownloadInitiatedWithCancellation:done];break;
        case 7:[wbDriver showDownloadDidStartExtractingUpdate];[wbDriver showExtractionReceivedProgress:0.75];break;
        case 8:[wbDriver showReadyToInstallAndRelaunch:^(SPUUserUpdateChoice choice){answer=30+(int)choice;}];break;
        case 9:[wbDriver showDownloadDidReceiveExpectedContentLength:20];[wbDriver showDownloadDidReceiveDataOfLength:10];break;
        case 10:[wbDriver showDownloadDidReceiveDataOfLength:UINT64_MAX];break;
        case 11:[wbDriver showInstallingUpdateWithApplicationTerminated:NO retryTerminatingApplication:done];break;
        case 12:[wbDriver stage:9 reply:^(NSInteger unused){answer++;}];wbDriver.detail=@"0.1.1";break;
    }
    return answer;
}
#endif

// Ordinary terminals host a Metal NSView above GPUI. Use the same AppKit
// accessory as the window's native tab controls, or a sibling in quick mode.
#import <objc/runtime.h>
static char wbUpdateKey;
static uint64_t wbUpdateClicked;
static NSInteger wbUpdateParent;
static NSPoint wbUpdateAnchor;
@interface WBUpdateButton : NSButton
@property(nonatomic) uint64_t epoch;
@property(nonatomic,weak) NSTitlebarAccessoryViewController *bar;
@end
@implementation WBUpdateButton
- (BOOL)mouseDownCanMoveWindow{return NO;}
- (void)pressed:(id)sender{
    if(!self.window || !self.epoch)return;
    NSRect rect=[self convertRect:self.bounds toView:nil];
    wbUpdateAnchor=NSMakePoint(NSMidX(rect),self.bar?0:NSHeight(self.window.contentView.bounds)-NSMidY(rect));
    wbUpdateParent=self.window.windowNumber;
    wbUpdateClicked=self.epoch;
    wbWakeActions();
}
@end
NSInteger wb_update_clicked(uint64_t epoch,float *point){
    if(!wbUpdateClicked)return 0;
    bool ok=epoch==wbUpdateClicked;
    wbUpdateClicked=0;
    if(!ok)return 0;
    point[0]=wbUpdateAnchor.x;
    point[1]=wbUpdateAnchor.y;
    return wbUpdateParent;
}
static void wbLayoutUpdateButton(NSWindow *w,WBUpdateButton *b){
    CGFloat width=MIN(246,ceil([b.title sizeWithAttributes:@{NSFontAttributeName:b.font}].width)+38);
    if(w!=wbQuick && (w.styleMask&NSWindowStyleMaskTitled)){
        b.frame=NSMakeRect(0,0,width,22);
        if(!b.bar || ![w.titlebarAccessoryViewControllers containsObject:b.bar]){
            [b removeFromSuperview];
            NSTitlebarAccessoryViewController *bar=[NSTitlebarAccessoryViewController new];
            bar.layoutAttribute=NSLayoutAttributeRight;
            bar.view=b;
            b.bar=bar;
            [w addTitlebarAccessoryViewController:bar];
        }
    }else{
        NSView *host=w.contentView;
        b.frame=NSMakeRect(NSWidth(host.bounds)-width-9,host.isFlipped?NSHeight(host.bounds)-31:9,width,22);
        b.autoresizingMask=NSViewMinXMargin|(host.isFlipped?NSViewMinYMargin:NSViewMaxYMargin);
        [host addSubview:b positioned:NSWindowAbove relativeTo:nil];
    }
}
// AppKit drops titlebar controllers when the titled style is removed.
// Reattach only the live button, never an old update or AppKit's tab bar.
static void wbRestoreUpdateAccessory(NSWindow *w){
    WBUpdateButton *b=objc_getAssociatedObject(w,&wbUpdateKey);
    if(b.epoch && w.contentView && w!=wbQuick && (w.styleMask&NSWindowStyleMaskTitled))
        wbLayoutUpdateButton(w,b);
}
void wb_update_button(void *ptr,uint64_t epoch,const char *symbol,const char *title,int style){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w)return;
    WBUpdateButton *b=objc_getAssociatedObject(w,&wbUpdateKey);
    if(!epoch&&!b)return;
    NSString *text=@(title), *name=@(symbol);
    if(b && b.epoch==epoch && [text isEqual:b.title] &&
       (w==wbQuick || !(w.styleMask&NSWindowStyleMaskTitled) ||
        (b.bar && [w.titlebarAccessoryViewControllers containsObject:b.bar])))return;
    if(!b){
        b=[[WBUpdateButton alloc] initWithFrame:NSMakeRect(0,0,120,22)];
        b.target=b;b.action=@selector(pressed:);
        b.bordered=NO;b.wantsLayer=YES;b.layer.cornerRadius=11;
        b.font=[NSFont systemFontOfSize:11 weight:NSFontWeightMedium];
        b.imagePosition=NSImageLeft;
        b.lineBreakMode=NSLineBreakByTruncatingTail;
        objc_setAssociatedObject(w,&wbUpdateKey,b,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    b.epoch=epoch;
    b.title=text;
    b.toolTip=text;
    b.image=[[NSImage imageWithSystemSymbolName:name accessibilityDescription:nil]
        imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:11 weight:NSFontWeightMedium]];
    NSColor *fg=style==1?NSColor.systemOrangeColor:style>=2?NSColor.whiteColor:NSColor.labelColor;
    NSColor *bg=style==1?[NSColor.systemOrangeColor colorWithAlphaComponent:0.2]:style==2?NSColor.controlAccentColor:NSColor.controlBackgroundColor;
    if(style==3 || style==4)bg=[NSColor.systemBlueColor blendedColorWithFraction:style==3?0.3:0.5 ofColor:NSColor.blackColor]?:NSColor.systemBlueColor;
    [b setAccessibilityLabel:text];
    b.contentTintColor=fg;
    b.attributedTitle=[[NSAttributedString alloc] initWithString:text attributes:@{NSFontAttributeName:b.font,NSForegroundColorAttributeName:fg}];
    b.layer.backgroundColor=bg.CGColor;
    dispatch_async(dispatch_get_main_queue(),^{
        if(b.epoch!=epoch||!w.contentView)return;
        if(!epoch){
            if(b.bar){
                NSUInteger index=[w.titlebarAccessoryViewControllers indexOfObjectIdenticalTo:b.bar];
                if(index!=NSNotFound)[w removeTitlebarAccessoryViewControllerAtIndex:index];
            }
            [b removeFromSuperview];
            objc_setAssociatedObject(w,&wbUpdateKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            return;
        }
        wbLayoutUpdateButton(w,b);
    });
}
#ifdef WB_FIXTURES
bool wb_update_press(void *ptr,bool press){
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBUpdateButton *button=objc_getAssociatedObject(w,&wbUpdateKey);
    if(!press)return !button;
    if(testing) fprintf(stderr,"Update bar=%d attached=%d title=%d epoch=%llu\n",button.bar!=nil,button.window==w,button.title.length!=0,(unsigned long long)button.epoch);
    if(!testing || !button || button.window!=w || !button.title.length || button.hiddenOrHasHiddenAncestor ||
       NSWidth(button.visibleRect)<1 || NSHeight(button.visibleRect)<1)return false;
    if(w==wbQuick){
        NSView *host=w.contentView;
        NSRect frame=button.frame;
        CGFloat bottom=host.isFlipped?NSHeight(host.bounds)-NSMaxY(frame):NSMinY(frame);
        if(button.bar || button.superview!=host || fabs(bottom-9)>0.5 ||
            fabs(NSWidth(host.bounds)-NSMaxX(frame)-9)>0.5)return false;
    }else if(!button.bar)return false;
    [button performClick:nil];
    return true;
}
#endif
