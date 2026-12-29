#include "dock_icon.h"

// AppKit graphics only. Copy the configuration before Ghostty releases it.
static NSImage *wbIconLayer(NSString *name) {
    NSURL *url=[NSBundle.mainBundle URLForResource:name withExtension:@"png" subdirectory:@"icons"];
    return url?[[NSImage alloc] initWithContentsOfURL:url]:nil;
}
static NSColor *wbIconColor(ghostty_config_color_s c) {
    return [NSColor colorWithSRGBRed:c.r/255. green:c.g/255. blue:c.b/255. alpha:1];
}
static NSImage *wbStyleIcon(NSString *frame,NSColor *ghost,NSArray<NSColor *> *colors) {
    NSImage *base=wbIconLayer([frame isEqual:@"aluminum"]?@"base":frame);
    NSImage *screen=wbIconLayer(@"screen-dark"),*mask=wbIconLayer(@"screen-mask");
    NSImage *outline=wbIconLayer(@"ghosty"),*crt=wbIconLayer(@"crt-effect"),*gloss=wbIconLayer(@"gloss");
    if(!base || !screen || !mask || !outline || !crt || !gloss || !ghost || !colors.count)return nil;
    CGColorSpaceRef rgb=CGColorSpaceCreateDeviceRGB();
    CGRect rect=CGRectMake(0,0,base.size.width,base.size.height);
    CGContextRef ctx=CGBitmapContextCreate(NULL,rect.size.width,rect.size.height,8,0,rgb,kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if(!ctx)return nil;
    NSArray *layers=@[base,screen,mask,outline,outline,crt,gloss];
    for(NSUInteger n=0;n<layers.count;n++){
        NSImage *layer=layers[n];
        CGImageRef image=[layer CGImageForProposedRect:NULL context:nil hints:nil];
        if(!image){CGContextRelease(ctx);return nil;}
        CGContextSaveGState(ctx);
        if(n==2 || n==4){
            CGContextClipToMask(ctx,rect,image);
            CGContextSetBlendMode(ctx,kCGBlendModeColor);
            if(n==4 || colors.count==1){
                CGContextSetFillColorWithColor(ctx,(n==4?ghost:colors.firstObject).CGColor);
                CGContextFillRect(ctx,rect);
            }else{
                NSMutableArray *stops=[NSMutableArray array];
                for(NSColor *color in colors)[stops addObject:(id)color.CGColor];
                CGGradientRef gradient=CGGradientCreateWithColors(NULL,(__bridge CFArrayRef)stops,NULL);
                if(!gradient){CGContextRelease(ctx);return nil;}
                CGContextDrawLinearGradient(ctx,gradient,CGPointZero,CGPointMake(0,rect.size.height),0);
                CGGradientRelease(gradient);
            }
        }else{
            CGContextSetBlendMode(ctx,n==5?kCGBlendModeOverlay:kCGBlendModeNormal);
            CGContextDrawImage(ctx,rect,image);
        }
        CGContextRestoreGState(ctx);
    }
    CGImageRef result=CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if(!result)return nil;
    NSImage *icon=[[NSImage alloc]initWithCGImage:result size:rect.size];
    CGImageRelease(result);
    return icon;
}

extern void wb_custom_icon(const char *,void *,void(*)(void *,const uint8_t *,size_t));
static void wbIconBytes(void *out,const uint8_t *data,size_t count) {
    [(__bridge NSMutableData *)out appendBytes:data length:count];
}
static NSString *wbIconString(ghostty_config_t cfg,const char *key){
    const char *p=NULL;
    return ghostty_config_get(cfg,&p,key,strlen(key)) && p?[NSString stringWithUTF8String:p]:@"";
}
#ifdef WB_FIXTURES
// Main-thread state, aligned with the same generation that AppKit displays.
static bool wbIconPending;
bool wb_fixture_icon_applied(void) {
    return testing && !wbIconPending;
}
#endif
// Serialize changes to the app's private tile suite. Never write Finder
// attributes or resource forks into the signed application bundle.
static void wbPublishTile(dispatch_queue_t queue,NSData *pixels){
    if(testing || ![NSBundle.mainBundle.bundleIdentifier isEqual:@"dev.rustworkbench.app"])return;
    dispatch_async(queue,^{@autoreleasepool{
        NSUserDefaults *defaults=[[NSUserDefaults alloc] initWithSuiteName:WB_TILE_DOMAIN];
        if(wbStoreTilePixels(defaults,pixels)){
            [NSDistributedNotificationCenter.defaultCenter postNotificationName:WB_TILE_CHANGE
                object:nil userInfo:nil deliverImmediately:YES];
        }
    }});
}
static void wbLoadIcon(ghostty_config_t cfg){
    NSString *key=wbIconString(cfg,"macos-icon");
    NSString *path=wbIconString(cfg,"macos-custom-icon");
    NSString *frame=wbIconString(cfg,"macos-icon-frame");
    NSColor *ghost=nil;
    NSMutableArray *colors=[NSMutableArray array];
    if([key isEqual:@"custom-style"]){
        ghostty_config_color_s c={0};
        ghostty_config_color_list_s screen={0};
        const char *g="macos-icon-ghost-color",*s="macos-icon-screen-color";
        if(ghostty_config_get(cfg,&c,g,strlen(g)))ghost=wbIconColor(c);
        if(ghostty_config_get(cfg,&screen,s,strlen(s)) && screen.colors)
            for(size_t i=0;i<screen.len;i++)[colors addObject:wbIconColor(screen.colors[i])];
    }
    static NSUInteger generation;
    static NSArray *last;
    NSArray *identity=@[key,frame,ghost ?: NSNull.null,colors];
    if(![key isEqual:@"custom"] && [last isEqual:identity])return;
    last=identity;
    NSUInteger request=++generation;
#ifdef WB_FIXTURES
    wbIconPending=![key isEqual:@"official"];
#endif
    static dispatch_queue_t queue;
    if(!queue)queue=dispatch_queue_create("dev.rustworkbench.app.icon",DISPATCH_QUEUE_SERIAL);
    if([key isEqual:@"official"]){
        NSApp.applicationIconImage=nil;
        wbPublishTile(queue,nil);
        return;
    }
    dispatch_async(queue,^{@autoreleasepool{
        NSImage *image=nil;
        if([key isEqual:@"custom-style"]){
            image=wbStyleIcon(frame,ghost,colors);
        }else if([key isEqual:@"custom"]){
            NSMutableData *data=[NSMutableData data];
            wb_custom_icon(path.UTF8String,(__bridge void *)data,wbIconBytes);
            if(data.length)image=[[NSImage alloc]initWithData:data];
        }else if([@[@"blueprint",@"chalkboard",@"microchip",@"glass",@"holographic",@"paper",@"retro",@"xray"] containsObject:key]){
            image=wbIconLayer(key);
        }
        NSData *pixels=wbTilePixels(image);
        dispatch_async(dispatch_get_main_queue(),^{
            if(request!=generation)return;
            NSApp.applicationIconImage=image;
            wbPublishTile(queue,pixels);
#ifdef WB_FIXTURES
            wbIconPending=false;
            if(testing)fprintf(stderr,"Dock image=%s valid=%d frame=%s colors=%zu\n",key.UTF8String,image.valid,frame.UTF8String,colors.count);
#endif
        });
    }});
}
