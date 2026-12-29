// Instrumented build only. Observe only this process's disposable zsh window.
// No frames are saved. Count the light text, excluding the teal cursor.
@interface WBEchoMetrics : NSObject<SCStreamOutput,SCStreamDelegate>
@property(nonatomic,strong) SCStream *stream;
@property(nonatomic,weak) WBTerminal *terminal;
@property(nonatomic) NSInteger baseline, index;
@property(nonatomic) double sent;
@property(nonatomic) BOOL scrolling;
@property(nonatomic) BOOL dragging;
@property(nonatomic) uintptr_t previousSurface;
@property(nonatomic) NSRect terminalRect;
@property(nonatomic) CGFloat scale;
@property(nonatomic,strong) dispatch_queue_t scrollQueue;
// Only the serial sample queue touches the following scroll frame state.
@property(nonatomic) BOOL finishedScroll;
@property(nonatomic) uint64_t priorTree,priorTerm;
@property(nonatomic) double firstFrame,nextHeartbeat;
@property(nonatomic,strong) NSMutableString *expected;
- (void)finish:(int)result;
@end
static WBEchoMetrics *wbEcho;
static int wbEchoResult;
static double wbHostSeconds(void){
    return CMTimeGetSeconds(CMClockGetTime(CMClockGetHostTimeClock()));
}
// Only the scroll sample queue submits these probes. Bound the backlog to
// one block per path, including when AppKit keeps servicing display links
// while work on the main dispatch queue waits. Neither block touches a view.
static void wbScrollHeartbeat(void){
    static atomic_bool dispatchPending,runLoopPending;
    if(!atomic_exchange(&dispatchPending,true)){
        double sent=wbHostSeconds();
        dispatch_async(dispatch_get_main_queue(),^{
            double ran=wbHostSeconds();
            fprintf(stderr,"WBHeartbeat path=gcd sent=%.7f ran=%.7f ms=%.4f\n",sent,ran,1000*(ran-sent));
            atomic_store(&dispatchPending,false);
        });
    }
    if(!atomic_exchange(&runLoopPending,true)){
        CFRunLoopRef loop=CFRunLoopGetMain();
        double sent=wbHostSeconds();
        CFRunLoopPerformBlock(loop,kCFRunLoopCommonModes,^{
            double ran=wbHostSeconds();
            fprintf(stderr,"WBHeartbeat path=cf sent=%.7f ran=%.7f ms=%.4f\n",sent,ran,1000*(ran-sent));
            atomic_store(&runLoopPending,false);
        });
        CFRunLoopWakeUp(loop);
    }
}
// Keep AppKit reads on the main thread. Ghostty's IOSurfaceLayer assigns
// contents after rendering. An identity change here is a producer diagnostic,
// not a count of displayed frames. Never retain or export the IOSurface.
bool wb_drag_ready(void){
    return wbEcho.dragging && wbEcho.scale>0;
}
void wb_scroll_drive(uint64_t us,uint64_t work,float top){
    WBTerminal *v=wbEcho.terminal;
    NSWindow *w=v.window;
    if(!w || !wbEcho.scrolling)return;
    NSRect rect=[v convertRect:v.visibleRect toView:nil],initial=wbEcho.terminalRect;
    BOOL geometry=wbEcho.dragging
        ? NSEqualPoints(initial.origin,rect.origin) && NSWidth(rect)==NSWidth(initial) &&
            fabs(NSHeight(rect)-NSHeight(initial))<=42
        : NSEqualRects(initial,rect);
    if(v.hiddenOrHasHiddenAncestor || (wbEcho.scale &&
        (wbEcho.scale!=w.backingScaleFactor || !geometry))){
        [wbEcho finish:-9];return;
    }
    double host=wbHostSeconds();
    uintptr_t surface=(uintptr_t)(__bridge void *)v.layer.contents;
    BOOL changed=surface && wbEcho.previousSurface && surface!=wbEcho.previousSurface;
    wbEcho.previousSurface=surface;
    fprintf(stderr,"WBDrive us=%llu work=%llu host=%.7f top=%.2f row=%llu surface=%d visible=%d key=%d height=%.2f\n",
            us,work,host,top,v.scrollState.offset,changed,!!(w.occlusionState&NSWindowOcclusionStateVisible),w.keyWindow,NSHeight(rect));
}
@implementation WBEchoMetrics
- (void)finish:(int)result {
    if(wbEcho!=self || wbEchoResult)return;
    wbEchoResult=result;
    [self.stream stopCaptureWithCompletionHandler:nil];
    self.stream=nil;
    wbEcho=nil;
}
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    dispatch_async(dispatch_get_main_queue(),^{[self finish:-1];});
}
- (void)nextKey {
    WBTerminal *v=self.terminal;
    if(!testing || !v.window || !v.surface || v.hasMarkedText || v.hiddenOrHasHiddenAncestor){
        [self finish:-2];return;
    }
    static const unsigned short keys[]={18,19,20,21,23};
    NSString *digit=[@"12345" substringWithRange:NSMakeRange(self.index%5,1)];
    [self.expected appendString:digit];
    self.sent=CMTimeGetSeconds(CMClockGetTime(CMClockGetHostTimeClock()));
    for(int i=0;i<2;i++){
        NSEvent *event=[NSEvent keyEventWithType:i?NSEventTypeKeyUp:NSEventTypeKeyDown
            location:NSZeroPoint modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:v.window.windowNumber context:nil characters:digit
            charactersIgnoringModifiers:digit isARepeat:NO keyCode:keys[self.index%5]];
        if(i)[v keyUp:event];else [v keyDown:event];
    }
}
- (BOOL)matches {
    WBTerminal *v=self.terminal;
    ghostty_selection_s rect={
        .top_left={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_TOP_LEFT},
        .bottom_right={.tag=GHOSTTY_POINT_VIEWPORT,.coord=GHOSTTY_POINT_COORD_BOTTOM_RIGHT}};
    ghostty_text_s data={0};
    if(!v.surface || !ghostty_surface_read_text(v.surface,rect,&data))return NO;
    NSString *screen=[[NSString alloc] initWithBytes:data.text length:data.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(v.surface,&data);
    NSString *flat=[[screen componentsSeparatedByCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet] componentsJoinedByString:@""];
    return [flat hasSuffix:self.expected];
}
// Restrict comparisons to interior regions occupied by scrolling text.
// Sample a grid of BGRA bytes and retain only the previous region hashes.
static uint64_t wbRegion(CVPixelBufferRef buffer, CGRect box) {
    const unsigned char *base=CVPixelBufferGetBaseAddress(buffer);
    size_t stride=CVPixelBufferGetBytesPerRow(buffer);
    NSInteger right=MIN(CGRectGetMaxX(box),CVPixelBufferGetWidth(buffer));
    NSInteger bottom=MIN(CGRectGetMaxY(box),CVPixelBufferGetHeight(buffer));
    uint64_t hash=0;
    for(NSInteger y=MAX(0,CGRectGetMinY(box));y<bottom;y+=2){
        const unsigned char *row=base+y*stride;
        for(NSInteger x=MAX(0,CGRectGetMinX(box));x<right;x+=2)
            hash=hash*31+row[x*4+1];
    }
    return hash;
}
- (void)endScroll:(int)result {
    self.finishedScroll=YES;
    dispatch_async(dispatch_get_main_queue(),^{[self finish:result];});
}
- (void)scrollSample:(CMSampleBufferRef)sample {
    if(self.finishedScroll)return;
    double received=wbHostSeconds();
    NSArray *attachments=(__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample,false);
    NSNumber *status=attachments.firstObject[SCStreamFrameInfoStatus];
    if(!status || (status.integerValue!=SCFrameStatusComplete && status.integerValue!=SCFrameStatusStarted)){
        fprintf(stderr,"WBStream host=%.7f status=%ld\n",received,status?(long)status.integerValue:-1L);
        return;
    }
    CVPixelBufferRef b=CMSampleBufferGetImageBuffer(sample);
    double t=CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample));
    if(!isfinite(t) || !b || CVPixelBufferGetPixelFormatType(b)!=kCVPixelFormatType_32BGRA){
        [self endScroll:-10];return;
    }
    NSNumber *display=attachments.firstObject[SCStreamFrameInfoDisplayTime];
    double shown=display?CMTimeGetSeconds(CMClockMakeHostTimeFromSystemUnits(display.unsignedLongLongValue)):0;
    NSRect r=self.terminalRect;
    double scale=self.scale;
    double y=CVPixelBufferGetHeight(b)-NSMaxY(r)*scale;
    CGRect bounds=CGRectMake(0,0,CVPixelBufferGetWidth(b),CVPixelBufferGetHeight(b));
    CGRect treeBox=CGRectMake(75*scale,155*scale,160*scale,145*scale);
    CGRect termBox=CGRectMake((NSMinX(r)+6)*scale,y+12*scale,78*scale,115*scale);
    if(self.dragging){
        // Two disjoint fixed screen strips. The first spans the GPUI tab
        // bar, the other stays below it and samples only terminal digits.
        treeBox=CGRectMake((NSMinX(r)+100)*scale,y-95*scale,210*scale,116*scale);
        termBox=CGRectMake((NSMinX(r)+6)*scale,y+48*scale,78*scale,64*scale);
    }
    if(!CGRectContainsRect(bounds,treeBox) || !CGRectContainsRect(bounds,termBox) ||
       CVPixelBufferLockBaseAddress(b,kCVPixelBufferLock_ReadOnly)!=kCVReturnSuccess){
        [self endScroll:-11];return;
    }
    uint64_t tree=wbRegion(b,treeBox);
    uint64_t term=wbRegion(b,termBox);
    CVPixelBufferUnlockBaseAddress(b,kCVPixelBufferLock_ReadOnly);
    double hashed=wbHostSeconds();
    if(received>=self.nextHeartbeat){
        self.nextHeartbeat=received+0.050;
        wbScrollHeartbeat();
    }
    if(!self.firstFrame)self.firstFrame=t;
    fprintf(stderr,"WBScroll t=%.4f tree=%d terminal=%d pts=%.7f display=%.7f received=%.7f hash_us=%.1f\n",
            (t-self.firstFrame)*1000,self.priorTree!=tree,self.priorTerm!=term,t,shown,received,(hashed-received)*1e6);
    self.priorTree=tree;
    self.priorTerm=term;
    if(t-self.firstFrame>=31)[self endScroll:1];
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    if(type!=SCStreamOutputTypeScreen || !CMSampleBufferIsValid(sample))return;
    if(self.scrolling){[self scrollSample:sample];return;}
    if(wbEchoResult)return;
    CVPixelBufferRef b=CMSampleBufferGetImageBuffer(sample);
    if(!b || CVPixelBufferGetPixelFormatType(b)!=kCVPixelFormatType_32BGRA)return;
    WBTerminal *v=self.terminal;
    if(!v.window){[self finish:-3];return;}
    NSRect r=[v convertRect:v.visibleRect toView:nil];
    double scale=v.window.backingScaleFactor;
    NSInteger width=CVPixelBufferGetWidth(b),height=CVPixelBufferGetHeight(b);
    NSInteger x0=MAX(0,ceil(NSMinX(r)*scale)),x1=MIN(width,floor(NSMaxX(r)*scale));
    NSInteger y0=MAX(0,height-floor(NSMaxY(r)*scale)),y1=MIN(height,y0+ceil(60*scale));
    if(CVPixelBufferLockBaseAddress(b,kCVPixelBufferLock_ReadOnly)!=kCVReturnSuccess)return;
    const unsigned char *bytes=CVPixelBufferGetBaseAddress(b);
    size_t stride=CVPixelBufferGetBytesPerRow(b);
    NSInteger light=0;
    for(NSInteger y=y0;y<y1;y++){
        const unsigned char *line=bytes+y*stride;
        for(NSInteger x=x0;x<x1;x++)if(line[x*4+2]>155 && line[x*4+1]>155 && line[x*4]>155)light++;
    }
    CVPixelBufferUnlockBaseAddress(b,kCVPixelBufferLock_ReadOnly);
    if(!self.sent){
        if(light<40 || !self.matches)return;
        fprintf(stderr,"WBEcho start=%ld scale=%.1f\n",(long)light,scale);
    }else{
        double duration=1000*(CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample))-self.sent);
        if(duration<=0 || light<=self.baseline+2 || !self.matches)return;
        fprintf(stderr,"WBEcho event=%ld ms=%.3f pixels=%ld\n",(long)++_index,duration,(long)(light-self.baseline));
        if(self.index==100){[self finish:1];return;}
    }
    self.baseline=light;
    [self nextKey];
}
- (void)start:(SCWindow *)window {
    if(@available(macOS 14.4,*)){
        SCContentFilter *filter=[[SCContentFilter alloc] initWithDesktopIndependentWindow:window];
        SCStreamConfiguration *cfg=[SCStreamConfiguration new];
        CGFloat scale=self.terminal.window.backingScaleFactor;
        cfg.width=round(window.frame.size.width*scale);
        cfg.height=round(window.frame.size.height*scale);
        cfg.showsCursor=NO;
        if(self.scrolling){
            if(self.dragging)fprintf(stderr,"WBDrag axis=height amplitude=40\n");
            // Sample images off the GPUI queue, using only frozen geometry.
            self.scrollQueue=dispatch_queue_create("dev.rustworkbench.app.scroll-samples",DISPATCH_QUEUE_SERIAL);
            self.terminalRect=[self.terminal convertRect:self.terminal.visibleRect toView:nil];
            self.scale=scale;
            NSScreen *screen=self.terminal.window.screen;
            fprintf(stderr,"WBScroll scale=%.2f hz=%ld refresh_ms=%.3f..%.3f\n",scale,
                    (long)screen.maximumFramesPerSecond,screen.minimumRefreshInterval*1000,screen.maximumRefreshInterval*1000);
            cfg.queueDepth=6;
            if(!strcmp(getenv("WB_SCROLL_METRICS"),"crop")){
                // Preserve native pixel scale while omitting unrelated panes.
                NSRect term=[self.terminal convertRect:self.terminal.visibleRect toView:nil];
                CGFloat width=MIN(window.frame.size.width, MAX(260,NSMinX(term)+110));
                cfg.sourceRect=CGRectMake(0,0,width,window.frame.size.height);
                cfg.width=round(width*scale);
                fprintf(stderr,"WBScroll crop=%zux%zu\n",cfg.width,cfg.height);
            }
        }
        cfg.ignoreShadowsSingleWindow=YES;
        cfg.includeChildWindows=NO;
        cfg.capturesAudio=NO;
        cfg.pixelFormat=kCVPixelFormatType_32BGRA;
        cfg.minimumFrameInterval=CMTimeMake(1,120);
        self.stream=[[SCStream alloc] initWithFilter:filter configuration:cfg delegate:self];
        NSError *error=nil;
        dispatch_queue_t queue=self.scrollQueue ?: dispatch_get_main_queue();
        if(![self.stream addStreamOutput:self type:SCStreamOutputTypeScreen sampleHandlerQueue:queue error:&error]){
            [self finish:-4];return;
        }
        [self.stream startCaptureWithCompletionHandler:^(NSError *issue){
            dispatch_async(dispatch_get_main_queue(),^{
                if(issue){[self finish:-5];return;}
                wbFlushTestWindow(self.terminal.window);
            });
        }];
    }
}
@end
int wb_echo_metrics(void *ptr) {
    if(wbEcho || wbEchoResult)return wbEchoResult;
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.window || !wb_probe(ptr,"WBReady321","WBFailure",false))return -6;
    if(@available(macOS 14.4,*)){
        NSInteger number=v.window.windowNumber;
        wbEcho=[WBEchoMetrics new];
        wbEcho.scrolling=getenv("WB_SCROLL_METRICS")!=NULL;
        wbEcho.dragging=wbEcho.scrolling && !strcmp(getenv("WB_SCROLL_METRICS"),"drag");
        wbEcho.expected=[@"WBReady321" mutableCopy];
        wbEcho.terminal=v;
        [SCShareableContent getCurrentProcessShareableContentWithCompletionHandler:^(SCShareableContent *content,NSError *error){
            dispatch_async(dispatch_get_main_queue(),^{
                for(SCWindow *window in content.windows){
                    if(window.windowID!=number || window.owningApplication.processID!=getpid())continue;
                    [wbEcho start:window];return;
                }
                [wbEcho finish:-7];
            });
        }];
        return 0;
    }
    return -8;
}
