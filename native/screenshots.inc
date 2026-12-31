// Isolated editing fixture only. Request the current process's own window,
// never an entire display, another process, the cursor or child windows.
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <VideoToolbox/VideoToolbox.h>
// Optional one-frame path for diagnosing SCScreenshotManager timeouts.
// Runs on the main queue, with exactly the same current-process window filter.
@interface WBWindowFrame : NSObject<SCStreamOutput,SCStreamDelegate>
@property(nonatomic,strong) SCStream *stream;
@property(nonatomic) unsigned observed;
@property(nonatomic,weak) NSWindow *window;
@property(nonatomic,copy) void (^finish)(CGImageRef,NSError *);
@end
static WBWindowFrame *wbCurrentFrame;
@implementation WBWindowFrame
- (void)complete:(CGImageRef)frame error:(NSError *)error {
    if(wbCurrentFrame!=self)return;
    [self.stream stopCaptureWithCompletionHandler:nil];
    self.finish(frame,error);
    self.finish=nil;
    self.stream=nil;
    wbCurrentFrame=nil;
}
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    dispatch_async(dispatch_get_main_queue(),^{[self complete:NULL error:error];});
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    if(type!=SCStreamOutputTypeScreen || !CMSampleBufferIsValid(sample))return;
    NSArray *attachments=(__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample,false);
    NSNumber *status=attachments.firstObject[SCStreamFrameInfoStatus];
    if(self.observed++<4)fprintf(stderr,"Window stream status=%ld buffer=%d\n",status?(long)status.integerValue:-1L,CMSampleBufferGetImageBuffer(sample)!=NULL);
    if(!status || (status.integerValue!=SCFrameStatusComplete && status.integerValue!=SCFrameStatusStarted))return;
    CVPixelBufferRef buffer=CMSampleBufferGetImageBuffer(sample);
    if(!buffer)return;
    CGImageRef frame=NULL;
    if(!VTCreateCGImageFromCVPixelBuffer(buffer,NULL,&frame) && frame){
        [self complete:frame error:nil];
        CGImageRelease(frame);
    }
}
- (void)start:(SCContentFilter *)filter configuration:(SCStreamConfiguration *)cfg {
    wbCurrentFrame=self;
    cfg.capturesAudio=NO;
    if(@available(macOS 15.0,*)) cfg.captureMicrophone=NO;
    cfg.pixelFormat=kCVPixelFormatType_32BGRA;
    self.stream=[[SCStream alloc] initWithFilter:filter configuration:cfg delegate:self];
    NSError *error=nil;
    if(![self.stream addStreamOutput:self type:SCStreamOutputTypeScreen sampleHandlerQueue:dispatch_get_main_queue() error:&error]){
        [self complete:NULL error:error];return;
    }
    [self.stream startCaptureWithCompletionHandler:^(NSError *issue){
        fprintf(stderr,"Window stream start=%zd\n",issue.code);
        dispatch_async(dispatch_get_main_queue(),^{
            if(issue){[self complete:NULL error:issue];return;}
            if(wbCurrentFrame!=self)return;
            NSWindow *window=self.window;
            fprintf(stderr,"Window stream visible=%d occluded=%d\n",window.isVisible,!(window.occlusionState & NSWindowOcclusionStateVisible));
            [window.contentView setNeedsDisplay:YES];
            [window.contentView.superview setNeedsDisplay:YES];
            for(NSView *view in window.contentView.subviews){
                if(!view.hidden){
                    [view.layer setNeedsDisplay];
                    [view.layer displayIfNeeded];
                }
            }
            [window displayIfNeeded];
            [CATransaction flush];
        });
    }];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,5*NSEC_PER_SEC),dispatch_get_main_queue(),^{
        if(wbCurrentFrame==self)[self complete:NULL error:[NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorTimedOut userInfo:nil]];
    });
}
@end
static void wbFlushTestWindow(NSWindow *window) {
    NSView *content=window.contentView;
    [content setNeedsDisplay:YES];
    [content.layer setNeedsDisplay];
    [content.layer displayIfNeeded];
    for(NSView *view in content.subviews){
        if(view.hidden)continue;
        [view.layer setNeedsDisplay];
        [view.layer displayIfNeeded];
    }
    [window displayIfNeeded];
    [CATransaction flush];
}
// Request the host view's real presentation callback, even if AppKit has
// suspended automatic display ticks. Never draw synchronously inside GPUI.
bool wb_fixture_occluded_capture(void *ptr);
void wb_fixture_refresh_window(void *ptr) {
    if (!testing || !ptr) return;
    __weak NSView *weak=(__bridge NSView *)ptr;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSView *view=weak;
        if(!view.window || !view.window.visible) return;
        if (!(view.window.occlusionState&NSWindowOcclusionStateVisible) &&
            [view isKindOfClass:NSClassFromString(@"GPUIView")] && view.layer &&
            [view respondsToSelector:@selector(displayLayer:)]) {
            // AppKit can discard displayIfNeeded on a covered sheet. Ask our
            // own GPUI view's layer delegate to present the pending scene.
            [(id<CALayerDelegate>)view displayLayer:view.layer];
        } else {
            [view.layer setNeedsDisplay];
            [view.layer displayIfNeeded];
        }
        wbFlushTestWindow(view.window);
    });
}
// The isolated search regression uses the default 1040 x 680 pt dark sheet.
// A snapshot of the Spinner or the preceding tab is not a successful capture.
static NSInteger wbSearchInk(NSBitmapImageRep *bitmap,CGFloat scale,NSRect rect,BOOL red) {
    NSInteger count=0;
    for(int y=NSMinY(rect);y<NSMaxY(rect);y++){
        for(int x=NSMinX(rect);x<NSMaxX(rect);x++){
            NSColor *c=[[bitmap colorAtX:floor(x*scale) y:floor(y*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
            if(red ? c.redComponent>.6 && c.redComponent>c.greenComponent+.12 : c.greenComponent>.51)count++;
        }
    }
    return count;
}
// Both remote selections are scrolled to the bottom of the visible list.
// The native name field can show the new value one frame before the Metal
// list. Check the highlight and distinguish "zulu" from the long mirror name
// on both sides, in addition to the probe's exact model and field checks.
static bool wbCheckRemoteBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label) {
    BOOL mirror=[label isEqual:@"remotes-multiple"];
    if(!mirror && ![label isEqual:@"remotes-end"])return true;
    CGFloat h=bitmap.pixelsHigh/scale;
    if(h<230 || bitmap.pixelsWide/scale<330)return false;
    NSColor *(^color)(CGFloat)=^NSColor *(CGFloat y){
        return [[bitmap colorAtX:floor(6*scale) y:floor(y*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    };
    NSColor *selected=color(h-17),*above=color(h-51);
    NSInteger row=wbSearchInk(bitmap,scale,NSMakeRect(10,h-28,31,23),NO);
    NSInteger suffix=wbSearchInk(bitmap,scale,NSMakeRect(53,h-28,74,23),NO);
    NSInteger name=wbSearchInk(bitmap,scale,NSMakeRect(172,81,31,23),NO);
    NSInteger detail=wbSearchInk(bitmap,scale,NSMakeRect(224,81,84,23),NO);
    BOOL valid=selected && above && selected.greenComponent>above.greenComponent+.045
        && row>12 && name>12 && (mirror ? suffix>25 && detail>25 : suffix==0 && detail==0);
    fprintf(stderr,"Remote pixels %s valid=%d row=%ld suffix=%ld name=%ld detail=%ld\n",
        label.UTF8String,valid,(long)row,(long)suffix,(long)name,(long)detail);
    return valid;
}
// Use the bottom-right native terminal's frame as the reference. An old
// GPUI layer with current native terminal text can otherwise look complete.
static bool wbCheckSplitBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label,NSRect active) {
    if(![label isEqual:@"nested-split"])return true;
    CGFloat x=NSMinX(active),y=NSMinY(active);
    if(NSWidth(active)<96 || NSHeight(active)<40 || x<120 || y<55 ||
       NSMaxX(active)*scale>bitmap.pixelsWide || NSMaxY(active)*scale>bitmap.pixelsHigh){
        fprintf(stderr,"Split pixels invalid frame x=%.1f y=%.1f w=%.1f h=%.1f\n",x,y,NSWidth(active),NSHeight(active));
        return false;
    }
    NSColor *(^color)(CGFloat,CGFloat)=^NSColor *(CGFloat a,CGFloat b){
        return [[bitmap colorAtX:floor(a*scale) y:floor(b*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    };
    CGFloat right=x+NSWidth(active)*.73;
    CGFloat delta=NSHeight(active)*.42;
    NSColor *left=color(x-81,y-delta);
    NSColor *top=color(right,y-delta);
    NSColor *bottom=color(right,y+delta);
    BOOL (^divider)(NSColor *)=^BOOL(NSColor *c){
        return c.redComponent < .18 && c.greenComponent > c.redComponent+.03 &&
               c.blueComponent > c.greenComponent+.03 && c.blueComponent<.31;
    };
    NSInteger vert=0,horiz=0;
    for(NSInteger i=-3*scale;i<=2*scale;i++){
        if(divider(color(x+i/scale,y+delta)))vert++;
        if(divider(color(right,y+i/scale)))horiz++;
    }
    BOOL valid=fabs(left.blueComponent-top.blueComponent)<.012 &&
        top.blueComponent-bottom.blueComponent>.025 && vert && horiz;
    fprintf(stderr,"Split pixels ready=%d blue=%ld,%ld,%ld dividers=%ld,%ld x=%.1f y=%.1f\n",
        valid,lround(left.blueComponent*255),lround(top.blueComponent*255),lround(bottom.blueComponent*255),
        (long)vert,(long)horiz,x,y);
    return valid;
}
// The two-destination fixture must show the create message, the number of
// destinations, and an enabled submit button. A loading frame has none of them.
static bool wbCheckPushBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label) {
    if(![label isEqual:@"tag-review"])return true;
    CGFloat w=bitmap.pixelsWide/scale,h=bitmap.pixelsHigh/scale;
    if(w<400 || h<210)return false;
    NSInteger create=0;
    for(NSInteger y=h-112;y<h-87;y++){
        for(NSInteger x=14;x<215;x++){
            NSColor *c=[[bitmap colorAtX:floor(x*scale) y:floor(y*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
            if(c.greenComponent>.5 && c.greenComponent>c.blueComponent+.10 && c.redComponent<c.greenComponent+.12)create++;
        }
    }
    NSInteger count=0;
    for(NSInteger y=h-75;y<h-50;y++){
        for(NSInteger x=14;x<110;x++){
            NSColor *c=[[bitmap colorAtX:floor(x*scale) y:floor(y*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
            if(c.greenComponent>.5 && c.blueComponent>=c.greenComponent)count++;
        }
    }
    NSInteger confirm=wbSearchInk(bitmap,scale,NSMakeRect(w-68,h-39,55,28),NO);
    BOOL valid=create>16 && count>16 && confirm>14;
    fprintf(stderr,"Push pixels ready=%d create=%ld count=%ld confirm=%ld\n",valid,(long)create,(long)count,(long)confirm);
    return valid;
}
// A closed error pane may disappear before the Metal layer underneath
// has the new list. Count both the list and the centered empty-state label.
static bool wbCheckRoundBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label){
    if(![label isEqual:@"round-empty"])return true;
    CGFloat w=bitmap.pixelsWide/scale,h=bitmap.pixelsHigh/scale;
    if(w<750 || h<400)return false;
    NSInteger rows=wbSearchInk(bitmap,scale,NSMakeRect(7,71,250,121),NO);
    NSInteger count=wbSearchInk(bitmap,scale,NSMakeRect(7,44,210,26),NO);
    NSInteger center=wbSearchInk(bitmap,scale,NSMakeRect((w+281)*0.5-102,h*0.5-15,204,65),NO);
    BOOL valid=rows==0 && count>12 && center>12;
    fprintf(stderr,"Round pixels empty=%d rows=%ld count=%ld message=%ld\n",valid,(long)rows,(long)count,(long)center);
    return valid;
}
// Sample the composited window, including any bars or native views which could
// cover the panel corners. Fixture widths vary with the display and font size.
static bool wbCheckWorkspaceBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label){
    if(![label isEqual:@"workspace"] && ![label isEqual:@"strip-restored"] &&
       ![label isEqual:@"strip-large"] && ![label isEqual:@"strip-narrow"])return true;
    CGFloat width=bitmap.pixelsWide/scale,height=bitmap.pixelsHigh/scale;
    if(width<478 || height<460 || scale<1)return false;
    CGFloat top=([label isEqual:@"strip-large"]?49:46)+5;
    CGFloat bottom=height-5,end=width-5;
    CGFloat right=54+floor((end-54)*.27-2.5),lower=top+floor((bottom-top)*.6-2.5);
    NSRect panes[]={NSMakeRect(5,top,44,bottom-top),NSMakeRect(54,top,right-54,lower-top),
        NSMakeRect(right+5,top,end-right-5,lower-top),NSMakeRect(54,lower+5,end-54,bottom-lower-5)};
    NSColor *separator=[[bitmap colorAtX:floor(51*scale) y:floor((top+20)*scale)]
        colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if(!separator)return false;
    BOOL (^gap)(CGFloat,CGFloat)=^BOOL(CGFloat x,CGFloat y){
        NSColor *c=[[bitmap colorAtX:floor(x*scale) y:floor(y*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        return c && MAX(fabs(c.redComponent-separator.redComponent),
            MAX(fabs(c.greenComponent-separator.greenComponent),fabs(c.blueComponent-separator.blueComponent)))<2.5/255.;
    };
    int corners=0,gaps=0,side=(int)round(9*scale),border=(int)round(5*scale);
    for(int i=0;i<4;i++)for(int corner=0;corner<4;corner++){
        BOOL valid=YES;
        for(int y=0;y<side && valid;y++)for(int x=0;x<side;x++){
            CGFloat dx=(x+.5)/scale,dy=(y+.5)/scale,distance=hypot(9-dx,9-dy);
            if(fabs(distance-9)*scale<1.25)continue; // leave edge anti-aliasing alone
            CGFloat sx=(corner&1)?NSMaxX(panes[i])-dx:NSMinX(panes[i])+dx;
            CGFloat sy=(corner&2)?NSMaxY(panes[i])-dy:NSMinY(panes[i])+dy;
            if(gap(sx,sy)!=(distance>9)){
                fprintf(stderr,"Workspace corner %s pane=%d edge=%d sample=%.2f,%.2f distance=%.2f\n",
                    label.UTF8String,i,corner,sx,sy,distance);
                valid=NO;
                break;
            }
        }
        corners+=valid;
    }
    for(int i=0;i<3;i++){
        BOOL valid=YES;
        for(int p=-1;p<=border;p++){
            CGFloat offset=(p+.5)/scale;
            BOOL isGap=i==2?gap(109,lower+offset):gap((i==0?49:right)+offset,top+14);
            if(isGap!=(p>=0 && p<border))valid=NO;
        }
        gaps+=valid;
    }
    fprintf(stderr,"Workspace geometry %s corners=%d gaps=%d scale=%.1f\n",label.UTF8String,corners,gaps,scale);
    return corners==16 && gaps==3;
}
static bool wbCheckRestoreBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label){
    if(![label isEqual:@"restore-file"] && ![label isEqual:@"restore"] &&
       ![label isEqual:@"restore-large"] && ![label isEqual:@"restore-binary"])return true;
    CGFloat width=bitmap.pixelsWide/scale,height=bitmap.pixelsHigh/scale;
    if(width<498 || height<318)return false;
    // Both samples are in the left margin, outside the text container.
    NSInteger x=floor(5*scale),delta=0;
    NSColor *header=[[bitmap colorAtX:x y:floor(28*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if(!header)return false;
    for(NSInteger i=0;i<12;i++){
        NSColor *body=[[bitmap colorAtX:x y:floor((height*0.5+i)*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        if(!body)return false;
        delta=MAX(delta,lround(255.*MAX(fabs(header.redComponent-body.redComponent),
            MAX(fabs(header.greenComponent-body.greenComponent),fabs(header.blueComponent-body.blueComponent)))));
    }
    NSInteger ink=wbSearchInk(bitmap,scale,NSMakeRect(12,103,260,71),NO);
    BOOL valid=ink>45 && delta<=2;
    fprintf(stderr,"Restore pixels %s valid=%d ink=%ld delta=%ld\n",label.UTF8String,valid,(long)ink,(long)delta);
    return valid;
}
static bool wbCheckTaskBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label,NSRect body){
    if(!getenv("WB_LOG_TEST") || [label isEqual:@"task-location"])return true;
    if(NSWidth(body)<320 || NSHeight(body)<120 || NSMinX(body)<5 || NSMinY(body)<0 ||
        NSMaxX(body)*scale>bitmap.pixelsWide+1 || NSMaxY(body)*scale>bitmap.pixelsHigh+1)return false;
    NSInteger ink=wbSearchInk(bitmap,scale,NSMakeRect(NSMinX(body)+5,NSMidY(body)-40,300,80),NO);
    NSInteger delta=999;
    for(NSInteger i=1;i<=48;i++){
        NSInteger y=floor((NSMinY(body)+i)*scale);
        NSColor *outside=[[bitmap colorAtX:floor((NSMinX(body)-4)*scale) y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        NSColor *inside=[[bitmap colorAtX:floor((NSMinX(body)+1)*scale) y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        if(inside && outside)delta=MIN(delta,lround(255.*MAX(fabs(inside.redComponent-outside.redComponent),
            MAX(fabs(inside.greenComponent-outside.greenComponent),fabs(inside.blueComponent-outside.blueComponent)))));
    }
    BOOL blank=[label isEqual:@"task-invalid"];
    BOOL valid=(blank?ink==0:ink>80) && delta<=2;
    fprintf(stderr,"Task pixels %s valid=%d ink=%ld delta=%ld body=%s\n",
        label.UTF8String,valid,(long)ink,(long)delta,NSStringFromRect(body).UTF8String);
    return valid;
}
static bool wbCheckSearchBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label){
    if(![label hasPrefix:@"search-"] || [label isEqual:@"search-open"])return true;
    NSString *name=[label substringFromIndex:7];
    if(bitmap.pixelsWide<1032*scale || bitmap.pixelsHigh<520*scale)return false;
    BOOL files=[@[@"files",@"recent",@"folder"] containsObject:name];
    BOOL error=[name isEqual:@"error"];
    BOOL blank=error || [name isEqual:@"empty"] || [name isEqual:@"none"];
    BOOL second=[@[@"selected",@"case",@"regex"] containsObject:name];
    BOOL removed=[name isEqual:@"removed-line"];
    // The query and scope rows are 37 and 30 points high. Inspect above
    // the first row too, so a clipped or shifted selection cannot pass.
    const NSInteger rowTop=104, textStride=46, recentHeader=17;
    NSInteger first=-1,last=-1;
    for(NSInteger y=rowTop-10;y<(removed?262:230);y++){
        NSColor *c=[[bitmap colorAtX:floor(5*scale) y:floor(y*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        if(c.greenComponent>.60){
            if(first<0)first=y;
            last=y;
        }
    }
    NSInteger buttons=wbSearchInk(bitmap,scale,NSMakeRect(925,40,106,27),NO);
    NSInteger title=wbSearchInk(bitmap,scale,NSMakeRect(8,113,167,42),error);
    NSInteger preview=wbSearchInk(bitmap,scale,NSMakeRect(13,437,164,63),NO);
    NSInteger start=rowTop+(removed?2*textStride:(second?textStride:([name isEqual:@"recent"]?recentHeader:0)));
    NSInteger height=files && ![name isEqual:@"folder"]?26:45;
    BOOL selection=blank ? first<0 : labs(first-start)<=3 && labs(last-first+1-height)<=2;
    BOOL valid=selection && (files?buttons==0:buttons>60) && title>12 && (files||blank?preview==0:preview>60);
    // The fixture selects the third result, then removes the matching line.
    // Expect one status line and no stale context from the previous selection.
    if(removed)valid=valid && wbSearchInk(bitmap,scale,NSMakeRect(13,468,280,43),NO)==0;
    fprintf(stderr,"Search pixels %s valid=%d line=%ld..%ld buttons=%ld title=%ld preview=%ld\n",label.UTF8String,valid,(long)first,(long)last,(long)buttons,(long)title,(long)preview);
    return valid;
}
// The background sheet and GPUI scene can be up to date while the terminal
// still presents a previous Metal frame. Sample inside the actual pane.
static bool wbCheckPaneBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label,NSRect pane,NSColorSpace *display) {
    if(![label isEqual:@"paper"] && ![label isEqual:@"custom-tree"])return true;
    const int rgb=[label isEqual:@"paper"] ? 0xf5f2e9 : 0x112b27;
    // ScreenCaptureKit can supply display-encoded bytes even when the
    // NSBitmapImageRep reports calibrated RGB. Compare the source samples
    // against the configured sRGB color and its actual screen encoding.
    NSColor *goal=wbRGB(rgb);
    NSColor *native=display.colorSpaceModel==NSColorSpaceModelRGB ? [goal colorUsingColorSpace:display] : nil;
    NSArray *targets=native ? @[goal,native] : @[goal];
    NSInteger hits=0;
    if(NSWidth(pane)>60 && NSHeight(pane)>40){
        for(int row=1;row<=3;row++)for(int col=1;col<=5;col++){
            NSInteger x=floor((NSMinX(pane)+NSWidth(pane)*col/6)*scale);
            NSInteger y=floor((NSMinY(pane)+NSHeight(pane)*row/4)*scale);
            if(x<0 || y<0 || x>=bitmap.pixelsWide || y>=bitmap.pixelsHigh)continue;
            NSColor *c=[bitmap colorAtX:x y:y];
            if(!c)continue;
            for(NSColor *target in targets){
                if(fabs(c.redComponent-target.redComponent)*255<=4 &&
                   fabs(c.greenComponent-target.greenComponent)*255<=4 &&
                   fabs(c.blueComponent-target.blueComponent)*255<=4){hits++;break;}
            }
        }
    }
    fprintf(stderr,"Terminal background %s valid=%d samples=%ld/15\n",label.UTF8String,hits>=10,(long)hits);
    return hits>=10;
}
static bool wbCheckAppearanceBitmap(NSBitmapImageRep *bitmap,CGFloat scale,NSString *label) {
    if(![label hasPrefix:@"bg-"])return true;
    BOOL custom=[label isEqual:@"bg-invalid"] || [label isEqual:@"bg-color"];
    CGFloat width=bitmap.pixelsWide/scale,height=bitmap.pixelsHigh/scale;
    if(width<225 || height<95)return false;
    // The sheet has a fixed system fill. Read the 12-point picker swatch
    // or the native color well, including the preview before Apply. A bad
    // hex value must leave the last valid color in the well.
    NSColor *color=[[bitmap colorAtX:floor((custom?102:96)*scale) y:floor(32*scale)] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    NSInteger r=lround(color.redComponent*255),g=lround(color.greenComponent*255),b=lround(color.blueComponent*255);
    // Test channel separations so a display profile shift is tolerated.
    BOOL teal=[label isEqual:@"bg-color"] || [label isEqual:@"bg-saved"];
    BOOL style=[label isEqual:@"bg-initial"] ? (g>=r && g-r<=6 && b-g>=3 && b-g<=12)
        : teal ? (g-r>=18 && b>=g)
        : (g-r>=6 && g-r<=17 && b-g>=13 && b-g<=26);
    BOOL valid=color && style && fabs(width-(custom?310:240))<=3 && fabs(height-(custom?133:102))<=3;
    fprintf(stderr,"Background pixels %s valid=%d color=%02lx%02lx%02lx\n",label.UTF8String,valid,(long)r,(long)g,(long)b);
    return valid;
}
static atomic_bool wbCapturing,wbMenuTracking;
static atomic_long wbCaptureNumber;
bool wb_fixture_window_occluded(void *ptr){
    if(!testing || !ptr)return false;
    NSWindow *window=[(__bridge NSView *)ptr window];
    return window.visible && !(window.occlusionState&NSWindowOcclusionStateVisible);
}
bool wb_fixture_occluded_capture(void *ptr){
    if(!testing || !ptr || !atomic_load(&wbCapturing))return false;
    NSWindow *window=[(__bridge NSView *)ptr window];
    return window.visible && window.windowNumber==atomic_load(&wbCaptureNumber)
        && !(window.occlusionState&NSWindowOcclusionStateVisible);
}
bool wb_fixture_pending(void){return atomic_load(&wbCapturing) || atomic_load(&wbMenuTracking);}
static void wbCaptureOwnWindow(NSWindow *,NSInteger,NSString *,NSString *,unsigned,NSRect);
void wb_fixture_screenshot(void *ptr,const char *name) {
    if(!testing || !name || !getenv("WB_SCREENSHOTS"))return;
    if(@available(macOS 14.4,*)){
        NSString *folder=[NSString stringWithUTF8String:getenv("WB_SCREENSHOTS")];
        NSString *label=[NSString stringWithUTF8String:name];
        NSString *file=[folder stringByAppendingPathComponent:[label stringByAppendingPathExtension:@"png"]];
        NSView *source=(__bridge NSView *)ptr;
        NSWindow *target=[source isKindOfClass:WBTerminal.class]?((WBTerminal *)source).fixtureWindow:source.window;
        if([label hasPrefix:@"quit-"] || [label isEqual:@"title-sheet"] || [label isEqual:@"gitlink-confirm"] ||
           [label isEqual:@"merge-discard"] || [label isEqual:@"round-end"] || [label isEqual:@"clipboard-confirm"]){
            NSWindow *sheet=target.attachedSheet;
            if(sheet && sheet.sheetParent==target)fprintf(stderr,"Attached confirmation %s visible=%d\n",name,sheet.visible);
            target=sheet;
        }
        if(!target || !target.visible){fprintf(stderr,"Snapshot unavailable %s\n",name);return;}
        atomic_store(&wbCaptureNumber,target.windowNumber);
        atomic_store(&wbCapturing,true);
        NSRect active=NSZeroRect;
        if([label isEqual:@"nested-split"] && source.window==target){
            NSRect r=[source convertRect:source.bounds toView:nil];
            active=NSMakeRect(NSMinX(r),target.frame.size.height-NSMaxY(r),NSWidth(r),NSHeight(r));
        }
        wbCaptureOwnWindow(target,target.windowNumber,file,label,0,active);
    }
}
static void wbCaptureOwnWindow(NSWindow *target,NSInteger number,NSString *file,NSString *label,unsigned retry,NSRect active){
    if(@available(macOS 14.4,*)){
        if(!target.visible || target.windowNumber!=number){
            atomic_store(&wbCapturing,false);
            fprintf(stderr,"Snapshot lost target %s\n",label.UTF8String);return;
        }
        CGFloat scale=target.backingScaleFactor;
        // An occluded GPUI window may not receive display-link events. Repaint
        // after the current entity update has ended, then let Metal present.
        BOOL searchSheet=[label hasPrefix:@"search-"] && ![label isEqual:@"search-open"];
        void (^refresh)(void)=^{
            // Foreground search sheets have already awaited presentation of
            // the current model. Leave CAMetalLayer to its display link.
            if(!searchSheet || !(target.occlusionState&NSWindowOcclusionStateVisible))wbFlushTestWindow(target);
        };
        dispatch_async(dispatch_get_main_queue(),refresh);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,180*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        refresh();
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,220*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        BOOL occluded=!(target.occlusionState&NSWindowOcclusionStateVisible);
        fprintf(stderr,"Capture window %s key=%d visible=%d occluded=%d view=%s\n",label.UTF8String,target.keyWindow,target.visible,!(target.occlusionState&NSWindowOcclusionStateVisible),NSStringFromClass(target.contentView.class).UTF8String);
        // A correct NSTextStorage and caret do not imply a visible document.
        // Check the fixture's yellow emoji in the first two lines of the editor.
        NSRect treeField=NSZeroRect;
        BOOL checkTree=[label isEqual:@"tree-filter"] || [label isEqual:@"tree-large"] || [label isEqual:@"tree-cleared"];
        if(checkTree){
            for(WBInput *q in wbFields){
                if(!q.treeFilter || q.window!=target || q.hiddenOrHasHiddenAncestor)continue;
                NSRect r=[q convertRect:q.bounds toView:nil];
                treeField=NSMakeRect(NSMinX(r),target.frame.size.height-NSMaxY(r),r.size.width,r.size.height);
                break;
            }
        }
        NSRect pane=NSZeroRect;
        NSColorSpace *display=target.screen.colorSpace;
        if([label isEqual:@"paper"] || [label isEqual:@"custom-tree"]){
            for(WBTerminal *v in wbTerminalViews.allObjects){
                if(v.window!=target || !v.surface || v.paneHidden || v.hiddenOrHasHiddenAncestor)continue;
                NSRect r=[v convertRect:v.visibleRect toView:nil];
                pane=NSMakeRect(NSMinX(r),target.frame.size.height-NSMaxY(r),NSWidth(r),NSHeight(r));
                break;
            }
        }
        NSRect taskBody=NSZeroRect;
        if(getenv("WB_LOG_TEST")){
            for(WBSourceView *editor in wbEditors){
                if(editor.window!=target||!editor.taskOutput||editor.hiddenOrHasHiddenAncestor)continue;
                NSScrollView *scroll=editor.enclosingScrollView;
                NSRect r=[scroll convertRect:scroll.bounds toView:nil];
                taskBody=NSMakeRect(NSMinX(r),target.frame.size.height-NSMaxY(r),NSWidth(r),NSHeight(r));
                break;
            }
        }
        NSRect sample=NSZeroRect;
        if([label isEqualToString:@"terminal-path"]){
            for(WBSourceView *editor in wbEditors){
                if(editor.window!=target||editor.hiddenOrHasHiddenAncestor||![editor.string isEqualToString:@"一行\n😀中文\n"])continue;
                NSRect r=[editor convertRect:editor.visibleRect toView:nil];
                sample=NSMakeRect(NSMinX(r),target.frame.size.height-NSMaxY(r),95,55);
                break;
            }
        }
        fprintf(stderr,"Capture requesting %s\n",label.UTF8String);
        [SCShareableContent getCurrentProcessShareableContentWithCompletionHandler:^(SCShareableContent *content,NSError *error){
            fprintf(stderr,"Capture enumerated %s\n",label.UTF8String);
            for(SCWindow *window in content.windows){
                if(window.windowID!=number || window.owningApplication.processID!=getpid())continue;
                SCContentFilter *filter=[[SCContentFilter alloc] initWithDesktopIndependentWindow:window];
                SCStreamConfiguration *cfg=[SCStreamConfiguration new];
                cfg.width=(size_t)round(window.frame.size.width*scale);
                cfg.height=(size_t)round(window.frame.size.height*scale);
                cfg.showsCursor=NO;
                cfg.ignoreShadowsSingleWindow=YES;
                cfg.includeChildWindows=NO;
                void (^writeImage)(CGImageRef,NSError *)=^(CGImageRef frame,NSError *failure){
                    if(!frame){atomic_store(&wbCapturing,false);fprintf(stderr,"Snapshot failed %s %s\n",label.UTF8String,failure.localizedDescription.UTF8String);return;}
                    NSBitmapImageRep *bitmap=[[NSBitmapImageRep alloc] initWithCGImage:frame];
                    // An occluded window can return its last composited surface
                    // on the first request. Keep the action paused, record the
                    // stale frame, and require the same check on the next one.
                    BOOL stale=!wbCheckPaneBitmap(bitmap,scale,label,pane,display)
                        || !wbCheckSplitBitmap(bitmap,scale,label,active)
                        || !wbCheckPushBitmap(bitmap,scale,label)
                        || !wbCheckWorkspaceBitmap(bitmap,scale,label)
                        || !wbCheckAppearanceBitmap(bitmap,scale,label)
                        || !wbCheckSearchBitmap(bitmap,scale,label)
                        || !wbCheckTaskBitmap(bitmap,scale,label,taskBody)
                        || !wbCheckRestoreBitmap(bitmap,scale,label)
                        || !wbCheckRoundBitmap(bitmap,scale,label)
                        || !wbCheckRemoteBitmap(bitmap,scale,label);
                    if(stale && occluded && retry<2){
                        fprintf(stderr,"Snapshot stale occluded %s retry=%u\n",label.UTF8String,retry+1);
                        dispatch_async(dispatch_get_main_queue(),^{
                            wbCaptureOwnWindow(target,number,file,label,retry+1,active);
                        });
                        return;
                    }
                    if([label isEqualToString:@"terminal-path"]){
                        NSInteger yellow=0;
                        for(NSInteger y=MAX(0,NSMinY(sample)*scale);y<MIN(bitmap.pixelsHigh,NSMaxY(sample)*scale)&&yellow<8;y++){
                            for(NSInteger x=MAX(0,NSMinX(sample)*scale);x<MIN(bitmap.pixelsWide,NSMaxX(sample)*scale);x++){
                                NSColor *c=[[bitmap colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                                if(c.redComponent>.80&&c.greenComponent>.48&&c.blueComponent<.38)yellow++;
                            }
                        }
                        fprintf(stderr,"Snapshot editor-body-visible=%s\n",yellow>=8?"true":"false");
                    }
                    if(checkTree){
                        NSInteger x=(NSInteger)((NSMaxX(treeField)-6)*scale);
                        NSInteger y=(NSInteger)(NSMinY(treeField)*scale);
                        NSInteger delta=999;
                        if(x>=0 && x<bitmap.pixelsWide && y>3*scale && y+3*scale<bitmap.pixelsHigh){
                            NSColor *inside=[[bitmap colorAtX:x y:y+3*scale] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                            NSColor *outside=[[bitmap colorAtX:x y:y-3*scale] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                            if(inside && outside)delta=lround(255.*MAX(fabs(inside.redComponent-outside.redComponent),
                                MAX(fabs(inside.greenComponent-outside.greenComponent),fabs(inside.blueComponent-outside.blueComponent))));
                        }
                        fprintf(stderr,"Tree fill %s matched=%d delta=%ld\n",label.UTF8String,delta<=2,(long)delta);
                    }
                    NSData *png=[bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                    NSError *issue=nil;
                    if(![png writeToFile:file options:NSDataWritingWithoutOverwriting error:&issue]){
                        atomic_store(&wbCapturing,false);fprintf(stderr,"Snapshot write failed %s %s\n",label.UTF8String,issue.localizedDescription.UTF8String);return;
                    }
                    atomic_store(&wbCapturing,false);
                    fprintf(stderr,"Snapshot %s %zux%zu scale=%.1f\n",label.UTF8String,CGImageGetWidth(frame),CGImageGetHeight(frame),scale);
                };
                if(getenv("WB_WINDOW_FRAME")){
                    dispatch_async(dispatch_get_main_queue(),^{
                        WBWindowFrame *shot=[WBWindowFrame new];
                        shot.finish=writeImage;
                        shot.window=target;
                        [shot start:filter configuration:cfg];
                    });
                }else if(getenv("WB_SAMPLE_BUFFER")){
                    cfg.pixelFormat=kCVPixelFormatType_32BGRA;
                    [SCScreenshotManager captureSampleBufferWithFilter:filter configuration:cfg completionHandler:^(CMSampleBufferRef sample,NSError *failure){
                        CGImageRef image=NULL;
                        CVPixelBufferRef buffer=sample?CMSampleBufferGetImageBuffer(sample):NULL;
                        if(buffer)VTCreateCGImageFromCVPixelBuffer(buffer,NULL,&image);
                        writeImage(image,failure);
                        if(image)CGImageRelease(image);
                    }];
                }else{
                    [SCScreenshotManager captureImageWithFilter:filter configuration:cfg completionHandler:writeImage];
                }
                return;
            }
            atomic_store(&wbCapturing,false);
            fprintf(stderr,"Snapshot missing %s %s\n",label.UTF8String,error.localizedDescription.UTF8String);
        }];
        });
        });
    }
}

// NSMenu enters AppKit event tracking. Select only a newly visible menu
// in this test process. A missing menu must fail the screenshot check.
static void wbCaptureTrackedMenu(NSWindow *w) {
    if(@available(macOS 14.4,*)){
        NSInteger number=w.windowNumber;
        CGFloat scale=w.backingScaleFactor;
        NSString *folder=[NSString stringWithUTF8String:getenv("WB_SCREENSHOTS")];
        NSString *file=[folder stringByAppendingPathComponent:@"appearance-trigger.png"];
        atomic_store(&wbCapturing,true);
        [SCShareableContent getCurrentProcessShareableContentWithCompletionHandler:^(SCShareableContent *content,NSError *error){
            for(SCWindow *menu in content.windows){
                if(menu.windowID!=number || menu.owningApplication.processID!=getpid())continue;
                SCContentFilter *filter=[[SCContentFilter alloc] initWithDesktopIndependentWindow:menu];
                SCStreamConfiguration *cfg=[SCStreamConfiguration new];
                cfg.width=round(menu.frame.size.width*scale);
                cfg.height=round(menu.frame.size.height*scale);
                cfg.showsCursor=NO;
                cfg.ignoreShadowsSingleWindow=YES;
                cfg.includeChildWindows=NO;
                [SCScreenshotManager captureImageWithFilter:filter configuration:cfg completionHandler:^(CGImageRef image,NSError *failure) {
                    if(image && atomic_load(&wbMenuTracking)){
                        NSBitmapImageRep *bitmap=[[NSBitmapImageRep alloc] initWithCGImage:image];
                        NSData *png=[bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                        if([png writeToFile:file options:NSDataWritingWithoutOverwriting error:NULL])
                            fprintf(stderr,"Snapshot appearance-trigger %zux%zu scale=%.1f\n",CGImageGetWidth(image),CGImageGetHeight(image),scale);
                    } else fprintf(stderr,"Appearance capture menu closed or failed %s\n",failure.localizedDescription.UTF8String);
                    atomic_store(&wbCapturing,false);
                }];
                return;
            }
            fprintf(stderr,"Appearance menu surface missing %s\n",error.localizedDescription.UTF8String);
            atomic_store(&wbCapturing,false);
        }];
    }
}
static void wbTrackAppearanceMenu(NSMenu *menu,NSWindow *owner,NSPoint point){
    if(!testing || !owner.visible || owner.attachedSheet)return;
    NSMutableSet *before=[NSMutableSet set];
    for(NSWindow *w in NSApp.windows)if(w.visible)[before addObject:w];
    __block NSInteger ticks=0;
    __block BOOL requested=NO;
    NSTimer *timer=[NSTimer timerWithTimeInterval:0.10 repeats:YES block:^(NSTimer *timer){
        ticks++;
        if(!requested && ticks>=2){
            for(NSWindow *w in NSApp.windows){
                if(!w.visible || [before containsObject:w] || !w.contentView)continue;
                NSString *name=NSStringFromClass(w.class);
                if(ticks==2)fprintf(stderr,"Appearance popup class=%s level=%ld size=%s\n",name.UTF8String,(long)w.level,NSStringFromSize(w.frame.size).UTF8String);
                if(![name containsString:@"Menu"] && w.level!=NSPopUpMenuWindowLevel)continue;
                if(NSWidth(w.frame)<65 || NSHeight(w.frame)<50)continue;
                requested=YES;
                wbCaptureTrackedMenu(w);
                break;
            }
        }
        if((requested && !atomic_load(&wbCapturing)) || (!requested && ticks>12) || ticks>65) {
            [timer invalidate];
            [menu cancelTracking];
        }
    }];
    [NSRunLoop.mainRunLoop addTimer:timer forMode:NSEventTrackingRunLoopMode];
    [menu popUpMenuPositioningItem:nil atLocation:point inView:nil];
    [timer invalidate];
    fprintf(stderr,"Appearance menu count=%ld observed=%d ticks=%ld\n",(long)menu.numberOfItems,requested,(long)ticks);
}
