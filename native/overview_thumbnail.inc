// Only tab overview may reuse a rendered thumbnail. Drag, export, copy and
// intent actions always read the current surface directly. Ghostty can cycle
// back to the same IOSurface after publishing newer frames, so ID alone is
// insufficient. Observe contents for the short lifetime of the cached image.
@interface WBOverviewFrame : NSObject
@property(nonatomic,weak) WBTerminal *terminal;
@property(nonatomic,weak) CALayer *layer;
@property(nonatomic) CGSize size;
@property(nonatomic) IOSurfaceID identifier;
@property(nonatomic) uint32_t seed;
@property(nonatomic,strong) id bitmap;
@property(nonatomic) size_t cost;
@property(atomic) BOOL changed;
@end

static char wbOverviewContents;
@implementation WBOverviewFrame
- (void)observeValueForKeyPath:(NSString *)key ofObject:(id)object
                        change:(NSDictionary *)change context:(void *)context {
    if(context==&wbOverviewContents)self.changed=YES;
    else [super observeValueForKeyPath:key ofObject:object change:change context:context];
}
- (void)dealloc {
    [_layer removeObserver:self forKeyPath:@"contents" context:&wbOverviewContents];
}
@end

// Main thread only. Neither a dormant terminal, its layer nor its IOSurface is
// owned by the cache. The delayed expiry block also holds no strong reference.
static NSMutableArray<WBOverviewFrame *> *wbOverviewFrames;
static void wbForgetOverviewFrame(WBTerminal *view) {
    for(NSUInteger i=wbOverviewFrames.count; i>0; i--){
        WBOverviewFrame *frame=wbOverviewFrames[i-1];
        if(!frame.terminal || frame.terminal==view || frame.changed)
            [wbOverviewFrames removeObjectAtIndex:i-1];
    }
}

static CGImageRef wbOverviewImage(WBTerminal *view,CGFloat width,CGFloat height) CF_RETURNS_RETAINED {
    if(!NSThread.isMainThread)return NULL;
    if(!view.surface || !view.window || view.passwordInput || NSIsEmptyRect(view.bounds) ||
       !isfinite(width) || !isfinite(height) || width<=0 || height<=0){
        wbForgetOverviewFrame(view);
        return NULL;
    }
    CALayer *layer=view.layer;
    id contents=layer.contents;
    if(!contents || CFGetTypeID((__bridge CFTypeRef)contents)!=IOSurfaceGetTypeID()){
        wbForgetOverviewFrame(view);
        return NULL;
    }
    IOSurfaceRef surface=(__bridge IOSurfaceRef)contents;
    IOSurfaceID identifier=IOSurfaceGetID(surface);
    uint32_t seed=IOSurfaceGetSeed(surface);
    CGSize size=CGSizeMake(width,height);
    for(WBOverviewFrame *frame in wbOverviewFrames){
        if(frame.terminal==view && frame.layer==layer && !frame.changed &&
           frame.identifier==identifier && frame.seed==seed && CGSizeEqualToSize(frame.size,size))
            return CGImageRetain((__bridge CGImageRef)frame.bitmap);
    }
    wbForgetOverviewFrame(view);
    CGImageRef image=wbPaneImage(view,width,height);
    if(!image)return NULL;
    const size_t budget=6*1024*1024;
    size_t cost=CGImageGetBytesPerRow(image)*CGImageGetHeight(image);
    if(cost>budget || layer.contents!=contents || IOSurfaceGetSeed(surface)!=seed)return image;
    if(!wbOverviewFrames)wbOverviewFrames=[NSMutableArray new];
    size_t total=cost;
    for(WBOverviewFrame *other in wbOverviewFrames)total+=other.cost;
    while(wbOverviewFrames.count>=4 || total>budget){
        total-=wbOverviewFrames.firstObject.cost;
        [wbOverviewFrames removeObjectAtIndex:0];
    }
    WBOverviewFrame *frame=[WBOverviewFrame new];
    frame.terminal=view;
    frame.size=size;
    frame.identifier=identifier;
    frame.seed=seed;
    frame.bitmap=(__bridge id)image;
    frame.cost=cost;
    [layer addObserver:frame forKeyPath:@"contents" options:0 context:&wbOverviewContents];
    frame.layer=layer;
    [wbOverviewFrames addObject:frame];
    __weak WBOverviewFrame *weak=frame;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,5*NSEC_PER_SEC),dispatch_get_main_queue(),^{
        WBOverviewFrame *expired=weak;
        if(expired)[wbOverviewFrames removeObjectIdenticalTo:expired];
    });
    return image;
}
