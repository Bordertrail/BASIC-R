// Instrumented build only. A separate ScreenCaptureKit stream tracks a
// single sheet in this process. Inspect the title ink and selection fill
// inside the real first row. It never stores or exports a pixel buffer.
@interface WBSearchTiming : NSObject<SCStreamOutput,SCStreamDelegate>
@property(nonatomic,weak) WBQuery *query;
@property(nonatomic,strong) SCStream *stream;
@property NSInteger index, layout;
@property double sent,clear,seen,render,display;
@property NSRect row;
@property CGFloat scale;
@property BOOL complete;
- (void)finish:(int)status;
@end
static WBSearchTiming *wbSearchTiming;
static int wbSearchStatus;
static NSRect wbInitialPrompt;
static _Atomic(double) wbSearchDebounce,wbSearchFirst;

// No AppKit access on the scanner thread. The host clock matches sample PTS.
void wb_search_time_started(void){atomic_store(&wbSearchDebounce,wbHostSeconds());}
void wb_search_time_first(void){
    double zero=0;
    atomic_compare_exchange_strong(&wbSearchFirst,&zero,wbHostSeconds());
}
void wb_search_time_layout(int index,bool complete,float x,float y,float width,float height){
    WBSearchTiming *sample=wbSearchTiming;
    if(!sample){
        if(index==-1 && complete)wbInitialPrompt=NSMakeRect(x,y,width,height);
        return;
    }
    sample.layout=index;
    sample.complete=complete;
    sample.row=NSMakeRect(x,y,width,height);
    if(index>=0 && sample.sent && !sample.render)sample.render=wbHostSeconds();
}
@implementation WBSearchTiming
- (void)finish:(int)status{
    if(wbSearchTiming!=self || wbSearchStatus)return;
    wbSearchStatus=status;
    [self.stream stopCaptureWithCompletionHandler:nil];
    self.stream=nil;
    wbSearchTiming=nil;
}
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error{
    dispatch_async(dispatch_get_main_queue(),^{[self finish:-1];});
}
- (void)type:(NSString *)s{
    NSTextView *input=self.query.input;
    if(!input.editable || input.hasMarkedText || input.window.firstResponder!=input){
        [self finish:-2];return;
    }
    [input insertText:s replacementRange:NSMakeRange(0,input.string.length)];
    if(![input.string isEqual:s])[self finish:-3];
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)kind {
    if(self!=wbSearchTiming || kind!=SCStreamOutputTypeScreen || !CMSampleBufferIsValid(sample))return;
    NSWindow *window=self.query.window;
    if(!window.sheetParent || self.scale!=window.backingScaleFactor){[self finish:-4];return;}
    if(self.layout< -1 || self.row.size.width<100)return;
    NSArray *attachments=(__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample,NO);
    NSNumber *state=attachments.firstObject[SCStreamFrameInfoStatus];
    if(!state || (state.integerValue!=SCFrameStatusComplete && state.integerValue!=SCFrameStatusStarted))return;
    double pts=CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample));
    if(!isfinite(pts)||pts<=MAX(self.clear,self.sent))return;
    CVPixelBufferRef b=CMSampleBufferGetImageBuffer(sample);
    if(!b||CVPixelBufferGetPixelFormatType(b)!=kCVPixelFormatType_32BGRA)return;
    NSInteger width=CVPixelBufferGetWidth(b),height=CVPixelBufferGetHeight(b);
    double scale=self.scale;
    NSInteger x=llround(NSMinX(self.row)*scale),y=llround(NSMinY(self.row)*scale);
    NSInteger bottom=MIN(y+floor(24*scale),MIN(height,floor(NSMaxY(self.row)*scale)));
    NSInteger right=MIN(width-2,x+floor(NSWidth(self.row)*scale)-40*scale);
    if(x<3 || y<0 || right-x<170*scale || bottom<=y+8*scale){[self finish:-5];return;}
    if(CVPixelBufferLockBaseAddress(b,kCVPixelBufferLock_ReadOnly)!=kCVReturnSuccess)return;
    const uint8_t *bytes=CVPixelBufferGetBaseAddress(b);
    size_t stride=CVPixelBufferGetBytesPerRow(b);
    NSInteger ink=0,filled=0;
    for(NSInteger row=y+2;row<bottom;row++){
        const uint8_t *p=bytes+row*stride;
        int level=p[4*(x-3)+1];
        if(abs((int)p[4*right+1]-level)>10)filled++;
        for(NSInteger col=x+4*scale;col<x+155*scale;col++){
            if(abs((int)p[col*4+1]-level)>65)ink++;
        }
    }
    CVPixelBufferUnlockBaseAddress(b,kCVPixelBufferLock_ReadOnly);
    BOOL selected=filled>(bottom-y)/2;
    if(!self.sent){
        // Each request starts from an observed blank-search prompt.
        if(selected || self.layout!=-1 || !self.complete || self.query.input.string.length || ink<8)return;
        atomic_store(&wbSearchFirst,0);atomic_store(&wbSearchDebounce,0);
        self.layout=-2;
        self.complete=NO;
        self.sent=wbHostSeconds();
        [self type:[NSString stringWithFormat:@"WorkbenchNeedle%03ld",(long)self.index%100]];
        return;
    }
    if(self.layout!=self.index%100 || !selected || ink<50 || !self.render || pts<self.render)return;
    if(!self.seen){
        self.seen=pts;
        NSNumber *shown=attachments.firstObject[SCStreamFrameInfoDisplayTime];
        self.display=shown?CMTimeGetSeconds(CMClockMakeHostTimeFromSystemUnits(shown.unsignedLongLongValue)):0;
    }
    if(!self.complete)return;
    double scan=atomic_load(&wbSearchDebounce),first=atomic_load(&wbSearchFirst);
    if(scan<self.sent || first<scan || self.render<first){[self finish:-6];return;}
    fprintf(stderr,"WBSearch n=%ld debounce=%.3f worker=%.3f layout=%.3f visible=%.3f total=%.3f display=%.3f ink=%ld key=%d occluded=%d\n",
        (long)self.index,1000*(scan-self.sent),1000*(first-scan),1000*(self.render-scan),
        1000*(self.seen-scan),1000*(self.seen-self.sent),self.display>scan?1000*(self.display-scan):-1.,
        (long)ink,window.keyWindow,!(window.occlusionState&NSWindowOcclusionStateVisible));
    if(++_index>100){[self finish:1];return;}
    self.sent=self.seen=self.render=self.display=0;
    self.layout=-2;
    self.complete=NO;
    self.clear=wbHostSeconds();
    [self type:@""];
}
- (void)begin:(SCWindow *)window API_AVAILABLE(macos(14.4)){
    SCContentFilter *filter=[[SCContentFilter alloc] initWithDesktopIndependentWindow:window];
    SCStreamConfiguration *cfg=[SCStreamConfiguration new];
    self.scale=self.query.window.backingScaleFactor;
    cfg.width=round(window.frame.size.width*self.scale);
    cfg.height=round(window.frame.size.height*self.scale);
    cfg.minimumFrameInterval=CMTimeMake(1,120);
    cfg.showsCursor=NO;
    cfg.capturesAudio=NO;
    cfg.includeChildWindows=NO;
    cfg.ignoreShadowsSingleWindow=YES;
    cfg.pixelFormat=kCVPixelFormatType_32BGRA;
    self.stream=[[SCStream alloc] initWithFilter:filter configuration:cfg delegate:self];
    NSError *error=nil;
    if(![self.stream addStreamOutput:self type:SCStreamOutputTypeScreen sampleHandlerQueue:dispatch_get_main_queue() error:&error]){
        [self finish:-7];return;
    }
    [self.stream startCaptureWithCompletionHandler:^(NSError *issue){
        dispatch_async(dispatch_get_main_queue(),^{
            if(issue){[self finish:-8];return;}
            wbFlushTestWindow(self.query.window);
        });
    }];
}
@end
int wb_search_time_poll(void *ptr) {
    if(!testing||!getenv("WB_SEARCH_METRICS"))return -9;
    if(wbSearchStatus)return wbSearchStatus;
    if(wbSearchTiming){
        WBSearchTiming *p=wbSearchTiming;
        if(wbHostSeconds()-MAX(p.sent,p.clear)>5.){
            fprintf(stderr,"WBSearch timeout n=%ld layout=%ld complete=%d frame=%s input=%tu sent=%.5f worker=%.5f render=%.5f seen=%.5f\n",
                (long)p.index,(long)p.layout,p.complete,NSStringFromRect(p.row).UTF8String,p.query.input.string.length,p.sent,atomic_load(&wbSearchFirst),p.render,p.seen);
            [p finish:-10];
        }
        return wbSearchStatus;
    }
    WBQuery *q=(__bridge WBQuery *)ptr;
    if(!q.searchPattern||!q.window.sheetParent||q.window.firstResponder!=q.input)return 0;
    if(@available(macOS 14.4,*)){
        WBSearchTiming *p=[WBSearchTiming new];
        p.query=q;p.layout=-2;p.clear=wbHostSeconds();
        if(!q.input.string.length && !NSIsEmptyRect(wbInitialPrompt)){
            p.row=wbInitialPrompt;p.layout=-1;p.complete=YES;
        }
        wbSearchTiming=p;
        NSInteger windowNumber=q.window.windowNumber;
        [SCShareableContent getCurrentProcessShareableContentWithCompletionHandler:^(SCShareableContent *content,NSError *error){
            dispatch_async(dispatch_get_main_queue(),^{
                if(wbSearchTiming!=p)return;
                for(SCWindow *window in content.windows){
                    if(window.windowID==windowNumber && window.owningApplication.processID==getpid()){
                        [p begin:window];
                        return;
                    }
                }
                [p finish:-11];
            });
        }];
        return 0;
    }
    return -12;
}
