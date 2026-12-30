// Exercise the cache with real CALayer contents and IOSurface seeds. No
// window is presented. Count readbacks independently of CI/Ghostty rendering.
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <IOSurface/IOSurface.h>
#import <assert.h>

@interface WBTerminal : NSObject
@property(nonatomic,strong) CALayer *layer;
@property(nonatomic) CGRect bounds;
@property(nonatomic) BOOL surface,window,passwordInput;
@end
@implementation WBTerminal
@end

static int captures;
static CGImageRef wbPaneImage(WBTerminal *view,CGFloat width,CGFloat height) CF_RETURNS_RETAINED {
    captures++;
    CGColorSpaceRef space=CGColorSpaceCreateDeviceRGB();
    CGContextRef context=CGBitmapContextCreate(NULL,width,height,8,0,space,kCGImageAlphaPremultipliedLast);
    CGImageRef frame=CGBitmapContextCreateImage(context);
    CGContextRelease(context);
    CGColorSpaceRelease(space);
    return frame;
}
#include "../native/overview_thumbnail.inc"

static WBTerminal *terminal(void) {
    WBTerminal *v=[WBTerminal new];
    v.surface=v.window=YES;
    v.bounds=CGRectMake(0,0,800,400);
    v.layer=[CALayer layer];
    NSDictionary *properties=@{(id)kIOSurfaceWidth:@800,(id)kIOSurfaceHeight:@400,
        (id)kIOSurfaceBytesPerElement:@4,(id)kIOSurfacePixelFormat:@(0x42475241)};
    v.layer.contents=CFBridgingRelease(IOSurfaceCreate((__bridge CFDictionaryRef)properties));
    assert(v.layer.contents);
    return v;
}

static void draw(WBTerminal *terminal,int width,int height){
    CGImageRef image=wbOverviewImage(terminal,width,height);
    assert(image && CGImageGetWidth(image)==width && CGImageGetHeight(image)==height);
    CGImageRelease(image);
}

int main(void){
    @autoreleasepool {
        WBTerminal *a=terminal(),*b=terminal();
        draw(a,100,50);
        draw(a,100,50);
        assert(captures==1);
        draw(a,200,100);
        assert(captures==2 && wbOverviewFrames.count==1);
        id contents=a.layer.contents;
        a.layer.contents=b.layer.contents;
        a.layer.contents=contents;
        draw(a,200,100);
        assert(captures==3);
        IOSurfaceRef surface=(__bridge IOSurfaceRef)contents;
        uint32_t old=IOSurfaceGetSeed(surface);
        assert(IOSurfaceLock(surface,0,NULL)==0);
        *(int *)IOSurfaceGetBaseAddress(surface)=42;
        assert(IOSurfaceUnlock(surface,0,NULL)==0);
        assert(IOSurfaceGetSeed(surface)!=old);
        draw(a,200,100);
        assert(captures==4);
        a.passwordInput=YES;
        assert(!wbOverviewImage(a,200,100) && !wbOverviewFrames.count);
        a.passwordInput=NO;
        draw(a,200,100);
        assert(captures==5);
        draw(b,200,100);
        assert(captures==6);
        wbForgetOverviewFrame(a);
        b.surface=NO;
        assert(!wbOverviewImage(b,200,100) && !wbOverviewFrames.count);
        NSMutableArray *views=[NSMutableArray new];
        for(int i=0;i<8;i++){
            WBTerminal *v=terminal();
            [views addObject:v];
            draw(v,200,100);
        }
        assert(wbOverviewFrames.count==4);
        for(WBTerminal *v in views)draw(v,1024,600);
        size_t bytes=0;
        for(WBOverviewFrame *f in wbOverviewFrames)bytes+=f.cost;
        assert(wbOverviewFrames.count==2 && bytes<=6*1024*1024);
        for(WBTerminal *v in views)wbForgetOverviewFrame(v);
        assert(!wbOverviewFrames.count);
        __weak WBTerminal *weak;
        @autoreleasepool{
            WBTerminal *shortLived=terminal();
            weak=shortLived;
            draw(shortLived,200,100);
        }
        assert(!weak);
        wbForgetOverviewFrame(nil);
        assert(!wbOverviewFrames.count);
        NSLog(@"Overview frame lifetime, size, layers, seeds, password and budget passed");
    }
}
