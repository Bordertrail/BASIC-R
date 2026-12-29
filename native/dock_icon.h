#pragma once
#import <AppKit/AppKit.h>

// The plug-in is hosted outside BASIC-R. Pass only the final pixels, never a
// user path or a Ghostty config, across the process boundary.
#define WB_TILE_DOMAIN @"dev.rustworkbench.app.dock-tile"
#define WB_TILE_PNG @"BASICRDockIconPNG"
#define WB_TILE_CHANGE @"dev.rustworkbench.app.dock-tile.changed"

static inline NSData *wbTilePixels(NSImage *image) {
    if(!image.valid)return nil;
    CGImageRef source=[image CGImageForProposedRect:NULL context:nil hints:nil];
    if(!source)return nil;
    const CGFloat side=512;
    CGFloat w=CGImageGetWidth(source),h=CGImageGetHeight(source);
    if(w<1||h<1)return nil;
    CGFloat scale=side/MAX(w,h);
    CGRect rect=CGRectMake((side-w*scale)/2,(side-h*scale)/2,w*scale,h*scale);
    CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx=CGBitmapContextCreate(NULL,side,side,8,0,space,kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(space);
    if(!ctx)return nil;
    CGContextSetInterpolationQuality(ctx,kCGInterpolationHigh);
    CGContextDrawImage(ctx,rect,source);
    CGImageRef preview=CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if(!preview)return nil;
    NSBitmapImageRep *rep=[[NSBitmapImageRep alloc] initWithCGImage:preview];
    CGImageRelease(preview);
    return [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

static inline BOOL wbStoreTilePixels(NSUserDefaults *defaults, NSData *pixels) {
    if(!defaults)return NO;
    id old=[defaults objectForKey:WB_TILE_PNG];
    if((!pixels&&!old)||[pixels isEqual:old])return NO;
    if(pixels)[defaults setObject:pixels forKey:WB_TILE_PNG];
    else [defaults removeObjectForKey:WB_TILE_PNG];
    // Publish the change only after the Dock host can load it.
    return [defaults synchronize];
}
