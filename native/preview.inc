#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

typedef BOOL (^WBAssetSink)(NSData *);
extern bool wb_asset(const char *, const char *, void *, bool (*)(void *, const uint8_t *, size_t));
static bool acceptAsset(void *context,const uint8_t *bytes,size_t length) {
    WBAssetSink sink=(__bridge WBAssetSink)context;
    __block BOOL keep=NO;
    // A single borrowed Rust chunk remains live until WebKit accepts it.
    // All scheme callbacks, including stop, are serialized on the main queue.
    dispatch_sync(dispatch_get_main_queue(),^{
        keep=sink([NSData dataWithBytes:bytes length:length]);
    });
    return keep;
}
static NSOperationQueue *wbAssetQueue(void){
    static NSOperationQueue *queue;
    static dispatch_once_t once;
    dispatch_once(&once,^{
        queue=[NSOperationQueue new];
        queue.maxConcurrentOperationCount=3;
        queue.qualityOfService=NSQualityOfServiceUserInitiated;
    });
    return queue;
}

@interface WBPreview : NSObject <WKURLSchemeHandler, WKNavigationDelegate>
@property(copy) NSString *root, *file, *link, *failure, *host;
@property(strong) NSData *html;
@property(strong) NSData *snapshot;
@property(copy) NSString *snapshotMime;
@property(strong) NSMapTable<id<WKURLSchemeTask>,NSOperation *> *pending;
@property(strong) WKNavigation *navigation;
@property(weak) WBSearch *searchField;
@property(nonatomic) BOOL loaded, reportLoaded, picture, reportZoom;
@property(nonatomic) int zoomPercent;
#ifdef WB_FIXTURES
@property(nonatomic) uint64_t measuringColors,measuredColors,loadCount,findCount;
@property(nonatomic) BOOL lastBackwards, failNext;
#endif
@end

@implementation WBPreview
- (NSString *)relative:(NSURL *)url {
    if(![url.scheme isEqual:@"wb-preview"] || ![url.host isEqual:_host] || url.user || url.password || url.port) return nil;
    NSString *path=[NSURLComponents componentsWithURL:url resolvingAgainstBaseURL:NO].path;
    if(![path hasPrefix:@"/"]) return nil;
    path=[path substringFromIndex:1];
    for(NSString *part in [path componentsSeparatedByString:@"/"]) {
        if(!part.length || [part isEqual:@"."] || [part isEqual:@".."] ||
           [part rangeOfString:@"\0"].location!=NSNotFound) return nil;
    }
    return path;
}
- (void)webView:(WKWebView *)web startURLSchemeTask:(id<WKURLSchemeTask>)task {
    NSURL *url=task.request.URL;
    NSString *path=[self relative:url];
    NSData *data=nil;
    NSString *mime=nil;
    if(!_file && [url.absoluteString isEqual:@"wb-preview://empty/"] && [task.request.HTTPMethod isEqual:@"GET"]) {
        data=[@"<!doctype html>" dataUsingEncoding:NSUTF8StringEncoding];
        mime=@"text/html; charset=utf-8";
    } else if(path && [task.request.HTTPMethod isEqual:@"GET"]) {
        if(_picture && [path isEqual:_file] && [url.query isEqual:@"wb-picture"]) {
            data=_snapshot;
            mime=_snapshotMime;
        } else if([path isEqual:_file]) {
#ifdef WB_FIXTURES
            if(testing && self.failNext) {
                self.failNext=NO;
                [task didFailWithError:[NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorCannotOpenFile userInfo:nil]];
                return;
            }
#endif
            data=_html;
            mime=@"text/html; charset=utf-8";
        } else if(!_picture) {
            NSString *ext=path.pathExtension.lowercaseString;
            UTType *type=[UTType typeWithFilenameExtension:ext];
            if([ext isEqual:@"css"]) mime=@"text/css";
            else if([type conformsToType:UTTypeImage] || [type conformsToType:UTTypeFont]) mime=type.preferredMIMEType;
        }
    }
    if(testing) NSLog(@"Preview scheme %@ %@ %lu",url,path,(unsigned long)data.length);
    if(!mime) {
        [task didFailWithError:[NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorUnsupportedURL userInfo:nil]];
        return;
    }
    NSDictionary *headers=@{@"Content-Type":mime,@"Cache-Control":@"no-store",
        @"X-Content-Type-Options":@"nosniff",
        @"Content-Security-Policy":@"default-src 'none'; style-src wb-preview: 'unsafe-inline'; img-src wb-preview: data:; font-src wb-preview: data:; base-uri 'none'; form-action 'none'"};
    NSHTTPURLResponse *response=[[NSHTTPURLResponse alloc] initWithURL:url statusCode:200 HTTPVersion:nil headerFields:headers];
    if(data){
        [task didReceiveResponse:response];
        [task didReceiveData:data];
        [task didFinish];
        return;
    }
    if(!_pending)_pending=[NSMapTable mapTableWithKeyOptions:NSPointerFunctionsObjectPointerPersonality valueOptions:NSPointerFunctionsStrongMemory];
    NSString *root=_root,*host=_host;
    __weak WBPreview *owner=self;
    NSBlockOperation *job=[NSBlockOperation new];
    __weak NSBlockOperation *ticket=job;
    __block BOOL started=NO;
    __block NSUInteger total=0;
    [_pending setObject:job forKey:task];
    WBAssetSink consume=^BOOL(NSData *chunk){
        WBPreview *handler=owner;
        if(!handler||!ticket||[handler.pending objectForKey:task]!=ticket||![host isEqual:handler.host])return NO;
        if(!started){
            started=YES;
            [task didReceiveResponse:response];
            if([handler.pending objectForKey:task]!=ticket)return NO;
        }
        if(chunk.length)[task didReceiveData:chunk];
        total+=chunk.length;
        return [handler.pending objectForKey:task]==ticket;
    };
    [job addExecutionBlock:^{
        BOOL ok=wb_asset(root.fileSystemRepresentation,path.UTF8String,(__bridge void *)consume,acceptAsset);
        dispatch_async(dispatch_get_main_queue(),^{
            WBPreview *handler=owner;
            if(!handler||!ticket||[handler.pending objectForKey:task]!=ticket)return;
            [handler.pending removeObjectForKey:task];
            if(!ok||![host isEqual:handler.host]){
                [task didFailWithError:[NSError errorWithDomain:NSURLErrorDomain code:started?NSURLErrorCancelled:NSURLErrorCannotOpenFile userInfo:nil]];
                return;
            }
            if(testing)fprintf(stderr,"Preview asset %s bytes=%zu main=%d\n",mime.UTF8String,total,NSThread.isMainThread);
            [task didFinish];
        });
    }];
    [wbAssetQueue() addOperation:job];
}
- (void)webView:(WKWebView *)web stopURLSchemeTask:(id<WKURLSchemeTask>)task {
    [[_pending objectForKey:task] cancel];
    [_pending removeObjectForKey:task];
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))reply {
    NSString *path=[self relative:action.request.URL];
    if(!_file || ([path isEqual:_file] && action.targetFrame.mainFrame)) {
        reply(WKNavigationActionPolicyAllow);
        return;
    }
    if(path && action.navigationType==WKNavigationTypeLinkActivated) self.link=path;
    reply(WKNavigationActionPolicyCancel);
}
- (void)webView:(WKWebView *)web didFinishNavigation:(WKNavigation *)nav {
    if(nav && nav==_navigation) {
        self.navigation=nil;
        self.failure=nil;
        self.loaded=self.reportLoaded=YES;
        WBSearch *field=self.searchField;
        if(field.destination==web && !field.input.hasMarkedText && field.stringValue.length)
            [field searchBackwards:field.backwards];
    }
    if(testing) NSLog(@"Preview loaded %@",web.URL);
}
- (void)webView:(WKWebView *)web didFailNavigation:(WKNavigation *)nav withError:(NSError *)error {
    if(!nav || nav!=_navigation) return;
    self.navigation=nil;
    self.loaded=self.reportLoaded=NO;
    self.failure=error.localizedDescription;
}
- (void)webView:(WKWebView *)web didFailProvisionalNavigation:(WKNavigation *)nav withError:(NSError *)error {
    [self webView:web didFailNavigation:nav withError:error];
}
@end

#ifdef WB_FIXTURES
void wb_fixture_preview_stats(void *ptr,uint64_t *out,bool failNext){
    if(!testing)return;
    WKWebView *web=(__bridge WKWebView *)ptr;
    WBPreview *handler=(WBPreview *)web.navigationDelegate;
    out[0]=handler.loadCount;
    out[1]=handler.findCount;
    out[2]=handler.lastBackwards;
    out[3]=handler.loaded;
    if(failNext)handler.failNext=YES;
}
static bool wbCloseColor(uint32_t actual,uint32_t expected){
    for(int i=0;i<24;i+=8)
        if(abs((int)((actual>>i)&255)-(int)((expected>>i)&255))>4)return false;
    return true;
}
// Sample the local Markdown view only. Content scripts stay disabled.
bool wb_fixture_preview_colors(void *ptr,uint32_t bg,uint32_t fg){
    WKWebView *web=(__bridge WKWebView *)ptr;
    WBPreview *handler=(WBPreview *)web.navigationDelegate;
    if(!testing || !web.window || web.loading || handler.navigation ||
       ![handler.file isEqual:@"配色.md"] || ![web.URL.host isEqual:handler.host] ||
       web.bounds.size.width<240 || web.bounds.size.height<100)return false;
    uint64_t key=1+(((uint64_t)bg<<24)|fg);
    if(handler.measuredColors==key)return true;
    if(handler.measuringColors)return false;
    handler.measuringColors=key;
    NSString *origin=handler.host;
    WKSnapshotConfiguration *config=[WKSnapshotConfiguration new];
    config.rect=NSMakeRect(0,0,240,100);
    config.afterScreenUpdates=YES;
    [web takeSnapshotWithConfiguration:config completionHandler:^(NSImage *image,NSError *error){
        if(![origin isEqual:handler.host])return;
        handler.measuringColors=0;
        if(!image || error)return;
        CGImageRef frame=[image CGImageForProposedRect:NULL context:nil hints:nil];
        if(!frame)return;
        size_t width=CGImageGetWidth(frame),height=CGImageGetHeight(frame);
        CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef buffer=CGBitmapContextCreate(NULL,width,height,8,4*width,space,
            kCGBitmapByteOrder32Big|kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(space);
        if(!buffer)return;
        CGContextDrawImage(buffer,CGRectMake(0,0,width,height),frame);
        const uint8_t *bytes=CGBitmapContextGetData(buffer);
        NSUInteger backdrop=0,text=0;
        uint32_t corner=0,farthest=0;
        int maxDifference=-1;
        for(size_t i=0;i<width*height;i++){
            const uint8_t *p=bytes+i*4;
            uint32_t rgb=p[0]<<16|p[1]<<8|p[2];
            if(i==0)corner=rgb;
            int difference=abs(p[0]-(int)(bg>>16))+abs(p[1]-(int)((bg>>8)&255))+abs(p[2]-(int)(bg&255));
            if(difference>maxDifference){maxDifference=difference;farthest=rgb;}
            if(wbCloseColor(rgb,bg))backdrop++;
            if(wbCloseColor(rgb,fg))text++;
        }
        CGContextRelease(buffer);
        bool ok=backdrop>=300 && text>=16;
        if(ok)handler.measuredColors=key;
        else fprintf(stderr,"Markdown sample size=%zux%zu actual=%06x farthest=%06x\n",width,height,corner,farthest);
        fprintf(stderr,"Markdown pixels bg=%06x ink=%06x matched=%d paper=%lu text=%lu\n",
            bg,fg,ok,backdrop,text);
    }];
    return false;
}
#endif

typedef struct { const uint8_t *bytes; size_t len; const void *owner; } WBPreviewBuffer;
extern void wb_release_preview(const void *owner);
static NSData *wbPreviewData(WBPreviewBuffer buffer) {
    if(!buffer.owner) return nil;
    if(!buffer.len) {
        wb_release_preview(buffer.owner);
        return NSData.data;
    }
    return [[NSData alloc] initWithBytesNoCopy:(void *)buffer.bytes length:buffer.len
        deallocator:^(void *bytes, NSUInteger length) { wb_release_preview(buffer.owner); }];
}
void wb_clear_preview(void *ptr) {
    WKWebView *web=(__bridge WKWebView *)ptr;
    WBPreview *handler=(WBPreview *)web.navigationDelegate;
    wbInvalidateWebThumbnail(web);
    if(!handler.file) return;
    handler.host=nil;
    handler.navigation=nil;
    handler.root=handler.file=handler.link=handler.failure=nil;
    handler.html=handler.snapshot=nil;
    handler.snapshotMime=nil;
    handler.loaded=handler.reportLoaded=handler.picture=handler.reportZoom=NO;
    [web stopLoading];
    // Blank under the same scheme. An about:blank navigation can swap the
    // WebContent process before the next tab, even in the same WKWebView.
    [web loadRequest:[NSURLRequest requestWithURL:[NSURL URLWithString:@"wb-preview://empty/"]]];
}
bool wb_preview(void *ptr,const char *directory,const char *file,WBPreviewBuffer contents,
                WBPreviewBuffer bitmap,const char *mime) {
    NSData *html=wbPreviewData(contents);
    NSData *snapshot=wbPreviewData(bitmap);
    bool picture=snapshot!=nil;
    WKWebView *web=(__bridge WKWebView *)ptr;
    WBPreview *handler=(WBPreview *)web.navigationDelegate;
    NSString *root=[NSString stringWithUTF8String:directory];
    NSString *path=[NSString stringWithUTF8String:file];
    if(!picture && !handler.picture && (handler.loaded || handler.navigation) && [handler.root isEqual:root] &&
       [handler.file isEqual:path] && [handler.html isEqualToData:html]) return true;
    wbInvalidateWebThumbnail(web);
    handler.picture=picture;
    handler.reportZoom=NO;
    handler.zoomPercent=0;
    handler.root=root;
    handler.file=path;
    handler.html=html;
    handler.snapshot=snapshot;
    handler.snapshotMime=mime ? [NSString stringWithUTF8String:mime] : nil;
    handler.link=nil;
    handler.loaded=handler.reportLoaded=NO;
    handler.navigation=nil;
    handler.failure=nil;
    WBSearch *field=handler.searchField;
    if(field.destination==web) {
        field.generation++;
        field.matched=field.missed=NO;
    }
    handler.host=NSUUID.UUID.UUIDString.lowercaseString;
#ifdef WB_FIXTURES
    handler.measuringColors=handler.measuredColors=0;
    handler.loadCount++;
#endif
    NSURLComponents *parts=[NSURLComponents new];
    parts.scheme=@"wb-preview";
    parts.host=handler.host;
    parts.path=[@"/" stringByAppendingString:handler.file];
    if(!parts.URL) return false;
    handler.navigation=[web loadRequest:[NSURLRequest requestWithURL:parts.URL
        cachePolicy:NSURLRequestReloadIgnoringLocalCacheData timeoutInterval:60]];
    return handler.navigation!=nil;
}
// The only script is our fixed layout operation in an isolated content world.
// Page scripts stay disabled. Never apply it to a user HTML document.
static bool wbScalePicture(WKWebView *web, int percent, double factor, double x, double y) {
    WBPreview *handler=(WBPreview *)web.navigationDelegate;
    NSString *host=handler.host;
    if(!handler.picture || !handler.loaded || handler.navigation || ![host isEqual:web.URL.host])return false;
    NSString *layout=
        @"if (location.hostname !== host) return null;"
         "const img = document.querySelector('main > img');"
         "if (!img?.naturalWidth || !img.naturalHeight) return null;"
         "const box = img.parentElement, before = img.getBoundingClientRect();"
         "if (!before.width || !before.height) return null;"
         "const px = x * innerWidth, py = y * innerHeight;"
         "const clamp = n => Math.max(0, Math.min(1, n));"
         "if (percent === 0) { delete img.wbZoom; img.removeAttribute('style'); box.scrollTo(0,0); return 0; }"
         // Keep the fractional part of the scroll offset in our isolated world.
         // WebKit rounds scroll positions to pixels, so repeated zooms can drift.
         "const prev = img.wbZoom;"
         "const dx = prev?.left === box.scrollLeft ? prev.dx : 0;"
         "const dy = prev?.top === box.scrollTop ? prev.dy : 0;"
         "const u = clamp((px - before.left + dx) / before.width);"
         "const v = clamp((py - before.top + dy) / before.height);"
         "const scale = percent > 0 ? percent / 100 :"
         "  Math.max(0.01, Math.min(16, (prev?.scale ?? before.width / img.naturalWidth) * factor));"
         "Object.assign(img.style, {maxWidth:'none', maxHeight:'none',"
         "  width:img.naturalWidth * scale + 'px', height:img.naturalHeight * scale + 'px'});"
         "const after = img.getBoundingClientRect();"
         "const left = box.scrollLeft + after.left + u * after.width - px;"
         "const top = box.scrollTop + after.top + v * after.height - py;"
         "box.scrollTo(Math.round(left), Math.round(top));"
         "const residue = n => Math.abs(n) <= 0.5 ? n : 0;"
         "img.wbZoom = {scale, left:box.scrollLeft, top:box.scrollTop,"
         "  dx:residue(left - box.scrollLeft), dy:residue(top - box.scrollTop)};"
         "return Math.max(1, Math.round(scale * 100));";
    [web callAsyncJavaScript:layout
        arguments:@{@"host":host,@"percent":@(percent),@"factor":@(factor),@"x":@(x),@"y":@(y)}
        inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld
        completionHandler:^(id value, NSError *error) {
            if(![host isEqual:handler.host])return;
            if(error || ![value isKindOfClass:NSNumber.class]){
                if(testing)NSLog(@"Picture zoom unavailable %@",error);
                return;
            }
            if(handler.zoomPercent!=[value intValue]){
                handler.zoomPercent=[value intValue];
                handler.reportZoom=YES;
            }
        }];
    return true;
}

// WebKit may route scroll events to an internal scrolling view. Resolve
// the pane under the pointer before dispatch, independent of keyboard focus.
static BOOL wbPictureWheel(NSWindow *window, NSPoint location, NSEvent *event) {
    if(!(event.modifierFlags & NSEventModifierFlagCommand) || !event.scrollingDeltaY ||
       !window || window.attachedSheet || NSApp.modalWindow)return NO;
    NSView *root=window.contentView;
    NSPoint testPoint=root.superview ? [root.superview convertPoint:location fromView:nil] : location;
    NSView *hit=[root hitTest:testPoint];
    while(hit && ![hit isKindOfClass:WKWebView.class])hit=hit.superview;
    WKWebView *web=(WKWebView *)hit;
    if(![web.navigationDelegate isKindOfClass:WBPreview.class] || NSIsEmptyRect(web.bounds))return NO;
    NSPoint p=[web convertPoint:location fromView:nil];
    double x=p.x/NSWidth(web.bounds), y=p.y/NSHeight(web.bounds);
    double delta=event.scrollingDeltaY*(event.hasPreciseScrollingDeltas ? 0.006 : 0.16);
    return wbScalePicture(web,-1,exp(fmax(-0.55,fmin(0.55,delta))),x,web.flipped ? y : 1-y);
}

bool wb_picture_zoom(void *ptr, unsigned percent) {
    return percent<=1600 && wbScalePicture((__bridge WKWebView *)ptr,percent,1,0.5,0.5);
}
#ifdef WB_FIXTURES
bool wb_fixture_picture_wheel(void *ptr,int delta,bool command) {
    WKWebView *web=(__bridge WKWebView *)ptr;
    if(!testing || !getenv("WB_VIEWER_TEST") || !web.window)return false;
    CGEventRef raw=CGEventCreateScrollWheelEvent(NULL,kCGScrollEventUnitLine,1,delta);
    if(!raw)return false;
    CGEventSetFlags(raw,command ? kCGEventFlagMaskCommand : 0);
    NSEvent *event=[NSEvent eventWithCGEvent:raw];
    CFRelease(raw);
    if(!event)return false;
    // Do not reenter GPUI's native view hit test during a Rust update.
    dispatch_async(dispatch_get_main_queue(),^{
        NSPoint p=NSMakePoint(NSMidX(web.bounds),NSMidY(web.bounds));
        BOOL handled=wbPictureWheel(web.window,[web convertPoint:p toView:nil],event);
        if(handled!=command)NSLog(@"Picture wheel unexpected handling cmd=%d handled=%d",command,handled);
    });
    return true;
}
#endif
int wb_take_picture_zoom(void *ptr) {
    WKWebView *web=(__bridge WKWebView *)ptr;
    WBPreview *handler=(WBPreview *)web.navigationDelegate;
    if(!handler.reportZoom)return -1;
    handler.reportZoom=NO;
    return handler.zoomPercent;
}

void wb_preview_event(void *ptr, void *context, void (*receive)(void *,const char *,bool)) {
    WKWebView *web=(__bridge WKWebView *)ptr;
    WBPreview *handler=(WBPreview *)web.navigationDelegate;
    if(handler.failure) {
        receive(context,handler.failure.UTF8String,true);
        handler.failure=nil;
    } else if(handler.reportLoaded) {
        handler.reportLoaded=NO;
        receive(context,NULL,false);
    } else if(handler.link) {
        receive(context,handler.link.UTF8String,false);
        handler.link=nil;
    }
}
