#import <CoreImage/CoreImage.h>
#import <IOSurface/IOSurface.h>

// Only use the selected terminal's rendered layer, never pixels from a
// neighbouring split, another window or the desktop.
static CGImageRef wbPaneImage(WBTerminal *v,CGFloat width,CGFloat height) CF_RETURNS_RETAINED {
    if(!NSThread.isMainThread || !v.surface || !v.window || v.passwordInput ||
       NSIsEmptyRect(v.bounds) || width<=0 || height<=0)return NULL;
    id contents=v.layer.contents;
    if(!contents || CFGetTypeID((__bridge CFTypeRef)contents)!=IOSurfaceGetTypeID())return NULL;
    CIImage *image=[CIImage imageWithIOSurface:(__bridge IOSurfaceRef)contents];
    CGRect rect=image.extent;
    if(CGRectIsEmpty(rect) || CGRectIsInfinite(rect))return NULL;
    CGFloat scale=MIN(1,MIN(width/rect.size.width,height/rect.size.height));
    CIImage *small=[image imageByApplyingTransform:CGAffineTransformMakeScale(scale,scale)];
    static CIContext *context;
    if(!context)context=[CIContext contextWithOptions:@{kCIContextCacheIntermediates:@NO}];
    return [context createCGImage:small fromRect:CGRectIntegral(small.extent) format:kCIFormatRGBA8 colorSpace:NSColorSpace.sRGBColorSpace.CGColorSpace deferred:NO];
}

@interface WBTerminalDragPanel : NSPanel
@property(nonatomic,weak) WBTerminal *source;
@end
@implementation WBTerminalDragPanel
- (BOOL)canBecomeKeyWindow {return NO;}
- (BOOL)canBecomeMainWindow {return NO;}
@end

void *wb_split_drag_image(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.window || v.hiddenOrHasHiddenAncestor || v.paneHidden || v.passwordInput)return NULL;
    NSSize size=NSMakeSize(NSWidth(v.bounds)*0.2,NSHeight(v.bounds)*0.2);
    CGFloat scale=v.window.backingScaleFactor;
    CGImageRef frame=wbPaneImage(v,size.width*scale,size.height*scale);
    if(!frame)return NULL;
    NSImage *snapshot=[[NSImage alloc] initWithCGImage:frame size:size];
    CGImageRelease(frame);
    WBTerminalDragPanel *panel=[[WBTerminalDragPanel alloc]
        initWithContentRect:NSMakeRect(0,0,size.width,size.height)
        styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    panel.source=v;
    panel.releasedWhenClosed=NO;
    panel.opaque=NO;
    panel.hasShadow=NO;
    panel.backgroundColor=NSColor.clearColor;
    panel.ignoresMouseEvents=YES;
    panel.excludedFromWindowsMenu=YES;
    panel.hidesOnDeactivate=YES;
    panel.restorable=NO;
    panel.animationBehavior=NSWindowAnimationBehaviorNone;
    panel.level=CGWindowLevelForKey(kCGDraggingWindowLevelKey);
    panel.collectionBehavior=NSWindowCollectionBehaviorTransient|NSWindowCollectionBehaviorIgnoresCycle|NSWindowCollectionBehaviorFullScreenAuxiliary;
    NSImageView *view=[[NSImageView alloc] initWithFrame:NSMakeRect(0,0,size.width,size.height)];
    view.image=snapshot;
    view.imageScaling=NSImageScaleAxesIndependently;
    panel.contentView=view;
    return (__bridge_retained void *)panel;
}
void wb_split_drag_move(void *image,void *ptr,double x,double y){
    WBTerminalDragPanel *panel=(__bridge WBTerminalDragPanel *)image;
    NSView *host=(__bridge NSView *)ptr;
    WBTerminal *v=panel.source;
    if(!v.surface || !host.window || v.window!=host.window || v.paneHidden ||
       v.hiddenOrHasHiddenAncestor || v.passwordInput || host.window.attachedSheet){
        [panel orderOut:nil];
        return;
    }
    NSPoint local=NSMakePoint(x,host.flipped?y:NSHeight(host.bounds)-y);
    NSPoint screen=[host.window convertPointToScreen:[host convertPoint:local toView:nil]];
    [panel setFrameOrigin:NSMakePoint(screen.x-NSWidth(panel.frame)/2,screen.y-NSHeight(panel.frame)/2)];
    if(!panel.visible)[panel orderFront:nil];
#ifdef WB_FIXTURES
    if(testing){
        BOOL sizing=fabs(NSWidth(panel.frame)-NSWidth(v.bounds)*0.2)<=1 && fabs(NSHeight(panel.frame)-NSHeight(v.bounds)*0.2)<=1;
        BOOL centered=fabs(NSMidX(panel.frame)-screen.x)<=1 && fabs(NSMidY(panel.frame)-screen.y)<=1;
        fprintf(stderr,"Split image scaled=%d centered=%d visible=%d passive=%d\n",sizing,centered,panel.visible,
            panel.ignoresMouseEvents && !panel.keyWindow && !panel.mainWindow);
    }
#endif
}
void wb_split_drag_end(void *image){
    WBTerminalDragPanel *panel=(__bridge_transfer WBTerminalDragPanel *)image;
    [panel orderOut:nil];
    panel.contentView=nil;
#ifdef WB_FIXTURES
    if(testing)fprintf(stderr,"Split image dismissed=%d\n",!panel.visible && !panel.contentView);
#endif
}
