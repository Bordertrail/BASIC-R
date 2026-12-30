// AppKit supplies the native overview (including its search field, animation,
// keyboard navigation and accessibility). Temporary windows display only
// snapshots of the inactive GPUI pages. No PTY, service or editor is cloned.
static void wbTraceOverview(NSString *phase, NSWindow *w){
#ifdef WB_FIXTURES
    if(getenv("WB_OV_TRACE"))fprintf(stderr,"OV %s host=%s key=%d mode=%ld auto=%d count=%ld bar=%d shown=%d mask=%lu responder=%s\n",
        phase.UTF8String,w.className.UTF8String,w.keyWindow,(long)w.tabbingMode,NSWindow.allowsAutomaticWindowTabbing,
        (long)w.tabbedWindows.count,w.tabGroup.tabBarVisible,w.tabGroup.overviewVisible,w.styleMask,w.firstResponder.className.UTF8String?:"-");
#endif
}
@class WBTabOverview;
@interface WBPreviewWindow:NSWindow<NSWindowDelegate>
@property(nonatomic,weak) WBTabOverview *overview;
@end

@interface WBTabOverview:NSResponder
@property(nonatomic,weak) NSWindow *owner,*picker;
@property(nonatomic,weak) NSResponder *previous;
@property(nonatomic,weak) NSResponder *focus;
@property(nonatomic,strong) NSMutableArray<NSWindow *> *windows;
@property(nonatomic,strong) id escape;
@property(nonatomic,copy) NSString *identifier;
@property(nonatomic) NSWindowTabbingMode mode;
@property(nonatomic) BOOL wasVisible,started,shown,finishing;
@property(nonatomic) NSRect original;
@property(nonatomic) NSInteger choice;
@property(nonatomic) NSTimeInterval deadline,returnBy;
- (void)choose:(NSInteger)index;
- (void)finish;
@end
static char wbOverviewKey;
static WBTabOverview *wbOverview(NSWindow *w){
    if([w isKindOfClass:WBPreviewWindow.class])return ((WBPreviewWindow *)w).overview;
    return objc_getAssociatedObject(w,&wbOverviewKey);
}
enum { WBOverviewPending=-1, WBOverviewCancel=-2, WBOverviewNew=-3, WBOverviewClose=-4 };

@implementation WBPreviewWindow
// The overview close control asks the delegate directly on macOS 15.
// Always defer a page close to Rust so the normal confirmation, editor
// guards, and undo history apply to the requested page.
- (BOOL)requestPageClose {
    WBTabOverview *session=self.overview;
    if(!session || session.finishing)return NO;
    NSUInteger index=[session.windows indexOfObjectIdenticalTo:self];
    if(index==NSNotFound)return NO;
    dispatch_async(dispatch_get_main_queue(),^{
        if(session.choice==WBOverviewPending)[session choose:WBOverviewClose-(NSInteger)index];
    });
    return YES;
}
- (BOOL)windowShouldClose:(NSWindow *)sender {return ![self requestPageClose];}
- (void)performClose:(id)sender {if(![self requestPageClose])[super performClose:sender];}
- (void)close {if(![self requestPageClose])[super close];}
- (void)newWindowForTab:(id)sender { [self.overview choose:WBOverviewNew]; }
@end

@implementation WBTabOverview
- (void)newWindowForTab:(id)sender { [self choose:WBOverviewNew]; }
- (void)choose:(NSInteger)index {
    if(self.finishing)return;
    self.choice=index;
    NSWindowTabGroup *group=self.owner.tabGroup;
    if(group.overviewVisible)group.overviewVisible=NO;
}
- (void)willClose:(NSNotification *)note { [self finish]; }
- (void)finish {
    if(self.finishing)return;
    self.finishing=YES;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    if(self.escape){[NSEvent removeMonitor:self.escape];self.escape=nil;}
    NSWindow *w=self.owner;
    BOOL focus=w && ([self.windows containsObject:NSApp.keyWindow] || (self.picker && self.picker==NSApp.keyWindow));
    if(w.nextResponder==self)w.nextResponder=self.previous;
    self.nextResponder=nil;
    if(w.tabGroup.overviewVisible)w.tabGroup.overviewVisible=NO;
    if(focus && w.tabGroup.selectedWindow!=w)w.tabGroup.selectedWindow=w;
    for(NSWindow *tab in self.windows){
        if(tab==w)continue;
        if([w.tabbedWindows containsObject:tab])[w.tabGroup removeWindow:tab];
        [tab orderOut:nil];
        [tab close];
    }
    [self.windows removeAllObjects];
    if(w){
        if(!self.wasVisible && w.tabGroup.tabBarVisible && w.tabbedWindows.count<=1)[w toggleTabBar:nil];
        w.tabbingMode=self.mode;
        if(self.identifier)w.tabbingIdentifier=self.identifier;
        if(focus && w.delegate && !w.attachedSheet){
            [w makeKeyAndOrderFront:nil];
            if([self.focus isKindOfClass:NSView.class] && ((NSView *)self.focus).window==w)
                [w makeFirstResponder:self.focus];
        }
        objc_setAssociatedObject(w,&wbOverviewKey,nil,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
}
- (void)present {
    NSWindow *w=self.owner;
    if(!w || !w.keyWindow || w.attachedSheet || self.finishing){self.choice=WBOverviewCancel;self.started=YES;return;}
    @try {
        wbTraceOverview(@"start",w);
        w.tabbingIdentifier=NSUUID.UUID.UUIDString;
        w.tabbingMode=NSWindowTabbingModePreferred;
        NSWindow *previous=nil;
        for(NSWindow *tab in self.windows){
            if(tab!=w){
                tab.tabbingIdentifier=w.tabbingIdentifier;
                tab.tabbingMode=NSWindowTabbingModePreferred;
                if(previous)[previous addTabbedWindow:tab ordered:NSWindowAbove];
                else [w addTabbedWindow:tab ordered:NSWindowBelow];
                wbTraceOverview(@"added",w);
                if(![w.tabbedWindows containsObject:tab]){self.choice=WBOverviewCancel;return;}
            }
            previous=tab;
        }
        if(w.tabGroup.selectedWindow!=w)w.tabGroup.selectedWindow=w;
        self.previous=w.nextResponder;
        self.nextResponder=self.previous;
        w.nextResponder=self;
        if(self.escape)[NSEvent removeMonitor:self.escape];
        __weak WBTabOverview *weak=self;
        self.escape=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *event){
            WBTabOverview *o=weak;
            if(o && (o.picker==NSApp.keyWindow || [o.windows containsObject:NSApp.keyWindow]) && event.keyCode==53 &&
               o.owner.tabGroup.overviewVisible){
                [o choose:WBOverviewCancel];
                return nil;
            }
            return event;
        }];
        wbTraceOverview(@"group",w);
        // Give AppKit a run-loop turn to install the tab group. GPUI
        // suppresses automatic grouping for its independent project windows.
        dispatch_async(dispatch_get_main_queue(),^{
            if(self.finishing || !w.keyWindow)return;
            BOOL automatic=NSWindow.allowsAutomaticWindowTabbing;
            @try{
                NSWindow.allowsAutomaticWindowTabbing=YES;
                if(w.tabGroup)w.tabGroup.overviewVisible=YES;
                else [w toggleTabOverview:nil];
                wbTraceOverview(@"toggled",w);
                self.shown=w.tabGroup.overviewVisible;
                if(self.shown)self.picker=NSApp.keyWindow;
            } @finally {NSWindow.allowsAutomaticWindowTabbing=automatic;}
        });
        self.deadline=NSProcessInfo.processInfo.systemUptime+1.2;
    } @catch(NSException *error) {
        NSLog(@"BASIC-R could not present window tabs: %@",error.name);
        self.choice=WBOverviewCancel;
    } @finally {self.started=YES;}
}
@end

bool wb_overview_start(void *ptr){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w.keyWindow || w.attachedSheet || wbOverview(w) || w.tabbedWindows.count>1)return false;
    WBTabOverview *o=[WBTabOverview new];
    o.owner=w;
    o.focus=w.firstResponder;
    o.original=w.frame;
    o.identifier=w.tabbingIdentifier;
    o.mode=w.tabbingMode;
    o.wasVisible=w.tabGroup.tabBarVisible;
    o.choice=WBOverviewPending;
    o.windows=[NSMutableArray array];
    __weak WBTabOverview *weak=o;
    o.escape=[NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *event){
        WBTabOverview *pending=weak;
        if(pending && !pending.started && pending.owner==NSApp.keyWindow && event.keyCode==53){
            [pending choose:WBOverviewCancel];
            wbWakeWindow(pending.owner);
            return nil;
        }
        return event;
    }];
    objc_setAssociatedObject(w,&wbOverviewKey,o,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    [NSNotificationCenter.defaultCenter addObserver:o selector:@selector(willClose:) name:NSWindowWillCloseNotification object:w];
    return true;
}
// WKWebView renders out of process. Keep its last displayed viewport in
// memory when leaving a document. A new navigation invalidates old callbacks.
void wb_leaving_document(void *ptr) {
    NSView *host=(__bridge NSView *)ptr;
    for(NSView *container in host.superview.subviews){
        if(container==host || container.hiddenOrHasHiddenAncestor)continue;
        for(NSView *view in container.subviews){
            if(![view isKindOfClass:WKWebView.class] || NSIsEmptyRect(view.bounds))continue;
            WKWebView *web=(WKWebView *)view;
            NSObject *token=[NSObject new];
            objc_setAssociatedObject(web,&wbWebGeneration,token,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            WKSnapshotConfiguration *options=[WKSnapshotConfiguration new];
            options.snapshotWidth=@(MIN(NSWidth(web.bounds),420.));
            options.afterScreenUpdates=NO;
            __weak WKWebView *weak=web;
            [web takeSnapshotWithConfiguration:options completionHandler:^(NSImage *image,NSError *error){
                WKWebView *target=weak;
                if(target && !error && image && objc_getAssociatedObject(target,&wbWebGeneration)==token)
                    objc_setAssociatedObject(target,&wbWebThumbnail,image,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            }];
        }
    }
}
typedef struct {void *view;float frame[4],clip[4];} WBPageLayer;
static CGRect wbLayerBounds(const float *r,uint32_t height){
    return CGRectMake(r[0],height-r[1]-r[3],r[2],r[3]);
}
static void wbDrawPageLayer(CGContextRef ctx,NSWindow *w,const WBPageLayer *layer,uint32_t height,CGFloat ratio){
    NSView *view=(__bridge NSView *)layer->view;
    CGRect frame=wbLayerBounds(layer->frame,height);
    CGRect clip=CGRectIntersection(frame,wbLayerBounds(layer->clip,height));
    if(view.window!=w || CGRectIsEmpty(clip))return;
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx,clip);
    if([view isKindOfClass:WBTerminal.class]){
        CGImageRef image=wbOverviewImage((WBTerminal *)view,NSWidth(frame)*ratio,NSHeight(frame)*ratio);
        if(image){CGContextDrawImage(ctx,frame,image);CGImageRelease(image);}
    } else if([view isKindOfClass:WKWebView.class]){
        NSImage *image=objc_getAssociatedObject(view,&wbWebThumbnail);
        CGImageRef bitmap=[image CGImageForProposedRect:NULL context:nil hints:nil];
        if(bitmap)CGContextDrawImage(ctx,frame,bitmap);
    } else if(view.layer && !NSIsEmptyRect(view.bounds)){
        CGContextTranslateCTM(ctx,NSMinX(frame),NSMinY(frame));
        CGContextScaleCTM(ctx,NSWidth(frame)/NSWidth(view.bounds),NSHeight(frame)/NSHeight(view.bounds));
        [view.layer renderInContext:ctx];
    }
    CGContextRestoreGState(ctx);
}
bool wb_overview_page(void *ptr,const char *name,const uint8_t *rgba,uint32_t width,uint32_t height,
                      uint32_t originalWidth,uint32_t originalHeight,double header,
                      const WBPageLayer *layers,size_t count){
    NSView *host=(__bridge NSView *)ptr;
    NSWindow *w=host.window;
    WBTabOverview *o=wbOverview(w);
    if(!o || o.started)return false;
    wbTraceOverview(rgba?@"image":@"active",w);
    if(!rgba){[o.windows addObject:w];return true;}
    @autoreleasepool {
        if(!width || !height || !originalWidth || !originalHeight)return false;
        // The provider borrows Rust's readback only for this synchronous draw.
        // Composite into the final bitmap. There is no full-size context or
        // cropped copy, even on a system without a Metal image scaler.
        CGFloat skip=MIN(round(w.backingScaleFactor*header),originalHeight-1);
        CGFloat ratio=MIN(1.,1000./originalWidth);
        NSSize size=NSMakeSize(round(originalWidth*ratio),MAX(1,round((originalHeight-skip)*ratio)));
        NSBitmapImageRep *rep=[[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:size.width
            pixelsHigh:size.height bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
            colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
        if(!rep)return false;
        NSGraphicsContext *context=[NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
        CGContextRef ctx=context.CGContext;
        if(!ctx)return false;
        CGDataProviderRef provider=CGDataProviderCreateWithData(NULL,rgba,(size_t)width*height*4,NULL);
        if(!provider)return false;
        CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGImageRef raw=CGImageCreate(width,height,8,32,(size_t)width*4,space,
            kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big,provider,NULL,YES,kCGRenderingIntentDefault);
        CGColorSpaceRelease(space);
        CGDataProviderRelease(provider);
        if(!raw)return false;
        CGContextSaveGState(ctx);
        CGContextSetInterpolationQuality(ctx,kCGInterpolationHigh);
        CGContextScaleCTM(ctx,size.width/originalWidth,size.height/(originalHeight-skip));
        CGContextDrawImage(ctx,CGRectMake(0,0,originalWidth,originalHeight),raw);
        CGContextFlush(ctx);
        CGImageRelease(raw);
        for(size_t i=0;i<count;i++)wbDrawPageLayer(ctx,w,&layers[i],originalHeight,ratio);
        CGContextRestoreGState(ctx);
        NSImage *image=[[NSImage alloc] initWithSize:size];
        [image addRepresentation:rep];
        WBPreviewWindow *tab=[[WBPreviewWindow alloc] initWithContentRect:w.frame
            styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        tab.releasedWhenClosed=NO;
        tab.restorable=NO;
        tab.excludedFromWindowsMenu=YES;
        tab.overview=o;
        tab.delegate=tab;
        tab.appearance=w.effectiveAppearance;
        tab.title=[NSString stringWithUTF8String:name];
        NSImageView *view=[NSImageView imageViewWithImage:image];
        view.imageScaling=NSImageScaleAxesIndependently;
        tab.contentView=view;
        [tab setFrame:w.frame display:YES];
        [o.windows addObject:tab];
        return true;
    }
}
bool wb_overview_preparing(void *ptr){
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBTabOverview *o=wbOverview(w);
    return o && !o.started && !o.finishing && o.choice==WBOverviewPending && w.keyWindow && !w.attachedSheet;
}
void wb_overview_show(void *ptr,bool ready){
    WBTabOverview *o=wbOverview([(__bridge NSView *)ptr window]);
    wbTraceOverview(ready?@"ready":@"failed",o.owner);
    dispatch_async(dispatch_get_main_queue(),^{
        if(!o || o.finishing || o.started)return;
        if(ready && o.choice==WBOverviewPending && [o.windows containsObject:o.owner])[o present];
        else {o.started=YES;o.choice=WBOverviewCancel;}
    });
}
bool wb_overview_close(void *ptr){
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBTabOverview *o=wbOverview(w);
    if(!o || o.finishing)return false;
    if(!o.started){[o choose:WBOverviewCancel];wbWakeWindow(w);return true;}
    NSUInteger index=[o.windows indexOfObjectIdenticalTo:w];
    if(index!=NSNotFound)dispatch_async(dispatch_get_main_queue(),^{[o choose:WBOverviewClose-(NSInteger)index];});
    return true;
}
NSInteger wb_overview_poll(void *ptr,bool valid){
    NSWindow *w=[(__bridge NSView *)ptr window];
    WBTabOverview *o=wbOverview(w);
    if(!o)return WBOverviewCancel;
    if(o.finishing)return WBOverviewPending;
    if(!o.started){
        if(valid && wb_overview_preparing(ptr))return WBOverviewPending;
        o.choice=WBOverviewCancel;
        o.started=YES;
    }
    wbTraceOverview(@"poll",w);
    if(valid && w.tabGroup.overviewVisible){o.shown=YES;return WBOverviewPending;}
    if(valid && !o.shown && o.choice==WBOverviewPending && NSProcessInfo.processInfo.systemUptime<o.deadline)
        return WBOverviewPending;
    // isOverviewVisible goes false at the start of the zoom-out animation.
    // Wait for AppKit to select the destination before dismantling the group.
    if(o.shown && ![o.windows containsObject:NSApp.keyWindow]){
        NSTimeInterval now=NSProcessInfo.processInfo.systemUptime;
        if(!o.returnBy)o.returnBy=now+0.8;
        if(now<o.returnBy)return WBOverviewPending;
    }
    NSInteger choice=valid?o.choice:WBOverviewCancel;
    if(choice==WBOverviewPending){
        NSUInteger index=[o.windows indexOfObjectIdenticalTo:w.tabGroup.selectedWindow];
        choice=index==NSNotFound?WBOverviewCancel:(NSInteger)index;
    }
#ifdef WB_FIXTURES
    if(getenv("WB_OV_TRACE"))fprintf(stderr,"OV result=%ld key=%s selected=%s\n",(long)choice,
        NSApp.keyWindow.className.UTF8String?:"-",w.tabGroup.selectedWindow.className.UTF8String?:"-");
#endif
    dispatch_async(dispatch_get_main_queue(),^{[o finish];});
    return choice;
}
