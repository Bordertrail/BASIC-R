// Supply macOS symbols at triple resolution, leaving placement and events to GPUI.
void wb_symbol(const char *name,uint32_t color,double size,void *context,void (*receive)(void *,const unsigned char *,size_t)){
    NSString *key=[NSString stringWithUTF8String:name];
    bool workspace=[key isEqual:@"project.workspace"];
    bool tools=[key isEqual:@"project.tools"];
    NSImage *image=nil;
    BOOL application=[key isEqual:@"workbench.icon"];
    if(application)image=NSApp.applicationIconImage;
    else if(!workspace && !tools){
        NSImageSymbolConfiguration *config=[NSImageSymbolConfiguration configurationWithPointSize:size weight:NSFontWeightRegular];
        image=[[NSImage imageWithSystemSymbolName:key accessibilityDescription:nil] imageWithSymbolConfiguration:config];
        if(!image)return;
    }
    NSSize points=application?NSMakeSize(128,128):image ? image.size : NSMakeSize(15,15);
    NSInteger width=ceil(points.width),height=ceil(points.height);
    NSBitmapImageRep *rep=[[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:width*3 pixelsHigh:height*3 bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
    if(!rep)return;
    rep.size=NSMakeSize(width,height);
    NSGraphicsContext *gc=[NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
    if(!gc)return;
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext=gc;
    NSRect bounds=NSMakeRect(0,0,width,height);
    if(image){
        [image drawInRect:bounds fromRect:NSZeroRect operation:NSCompositingOperationCopy fraction:1];
        if(!application){[wbRGB(color) setFill];NSRectFillUsingOperation(bounds,NSCompositingOperationSourceIn);}
    }else{
        NSAffineTransform *scale=[NSAffineTransform transform];
        [scale translateXBy:0 yBy:15];
        [scale scaleXBy:15./24 yBy:-15./24];
        [scale concat];
        NSBezierPath *path=[NSBezierPath bezierPath];
        if(workspace){
            [path appendBezierPathWithRoundedRect:NSMakeRect(3,3,18,18) xRadius:2 yRadius:2];
            [path moveToPoint:NSMakePoint(3,9)];[path lineToPoint:NSMakePoint(21,9)];
            [path moveToPoint:NSMakePoint(9,9)];[path lineToPoint:NSMakePoint(9,21)];
        }else{
            const NSPoint origins[]={{3,5},{3,13},{11,13},{14,2}};
            for(int i=0;i<4;i++)[path appendBezierPathWithRoundedRect:NSMakeRect(origins[i].x,origins[i].y,8,8) xRadius:1.5 yRadius:1.5];
        }
        path.lineWidth=1.8;
        [wbRGB(color) setStroke];
        [path stroke];
    }
    [NSGraphicsContext restoreGraphicsState];
    NSData *data=[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    if(data.length)receive(context,data.bytes,data.length);
}
double wb_tree_title_width(const char *title){
    NSFont *font=wbTreeFont ?: wbInterfaceFont ?: [NSFont systemFontOfSize:13];
    font=[NSFontManager.sharedFontManager convertFont:font toHaveTrait:NSBoldFontMask] ?: font;
    return ceil([[NSString stringWithUTF8String:title] sizeWithAttributes:@{NSFontAttributeName:font}].width);
}
double wb_title_width(const char *title){
    NSFont *font=wbInterfaceFont ?: [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
    return ceil([[NSString stringWithUTF8String:title] sizeWithAttributes:@{NSFontAttributeName:font}].width);
}
