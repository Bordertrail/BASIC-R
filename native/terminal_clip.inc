#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
static NSPasteboard *filePasteboard(void);
// Match Ghostty's named selection pasteboard lifetime, scoped to this
// application. An integration test must never use an installed app's board.
static NSPasteboard *wbSelectionBoard(void){
    static NSPasteboard *fixture;
    NSString *identifier=NSBundle.mainBundle.bundleIdentifier;
    if(testing || !identifier.length){
        if(!fixture)fixture=[NSPasteboard pasteboardWithUniqueName];
        return fixture;
    }
    return [NSPasteboard pasteboardWithName:[identifier stringByAppendingString:@".selection"]];
}
static uint64_t wbNextClip;

// Borrowed libghostty representations expire when the callback returns.
// Own an immutable snapshot for the lifetime of a single review.
@interface WBClip : NSObject
@property(nonatomic,copy) NSArray<NSString *> *types,*available;
@property(nonatomic,copy) NSArray<NSData *> *data;
@property(nonatomic) void *state;
@property(nonatomic) BOOL canRemember;
@property(nonatomic) uint64_t token,pid;
@property(nonatomic) ghostty_clipboard_request_e reason;
@property(nonatomic) ghostty_clipboard_e location;
@end
@implementation WBClip
@end

static NSString *wbPasteType(NSString *mime){
    if([mime isEqual:@"text/plain"])return NSPasteboardTypeString;
    return [UTType typeWithMIMEType:mime].identifier ?: mime;
}
#include "pasteboard_text.inc"
static uint64_t wbDropProcess(WBTerminal *v){
    if(!v.surface || v.exited || v.locked || v.parked || v.clip || v.hasMarkedText || v.leadSurrogate ||
       !v.window || v.window.attachedSheet || v.hiddenOrHasHiddenAncestor || ghostty_surface_process_exited(v.surface))return 0;
    return ghostty_surface_foreground_pid(v.surface);
}
static BOOL wbQueueDrop(WBTerminal *v,uint64_t pid,NSString *content){
    if(!content.length || !pid || wbDropProcess(v)!=pid)return NO;
    NSData *text=[content dataUsingEncoding:NSUTF8StringEncoding];
    if(!text.length || memchr(text.bytes,0,text.length))return NO;
    __weak WBTerminal *target=v;
    __weak NSWindow *window=v.window;
    ghostty_surface_t surface=v.surface;
    dispatch_async(dispatch_get_main_queue(),^{
        WBTerminal *view=target;
        if(!view || !window || view.window!=window || view.surface!=surface || wbDropProcess(view)!=pid)return;
        // libghostty checks bracketed paste and handles any required
        // multiline confirmation using the existing WBClip callbacks.
        ghostty_surface_paste_text(view.surface,text.bytes,text.length);
    });
    return YES;
}
bool wb_drop_project_path(void *ptr,const char *path){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!path)return false;
    return wbQueueDrop(v,wbDropProcess(v),wbEscapeShellPath([NSString stringWithUTF8String:path]));
}
static WBClip *wbSnapshot(const ghostty_clipboard_content_s *contents,size_t count){
    WBClip *clip=[WBClip new];
    NSMutableArray *types=[NSMutableArray array],*data=[NSMutableArray array];
    for(size_t i=0;i<count;i++){
        NSString *mime=contents[i].mime?[NSString stringWithUTF8String:contents[i].mime]:nil;
        if(!mime.length||[types containsObject:mime])return nil;
        [types addObject:mime];
        [data addObject:[NSData dataWithBytes:contents[i].data length:contents[i].len]];
    }
    clip.types=types;clip.data=data;
    return clip;
}
static void wbComplete(WBTerminal *v,WBClip *clip,BOOL confirmed,BOOL remember){
    NSUInteger n=clip.types.count,m=clip.available.count;
    ghostty_clipboard_content_s *items=calloc(MAX(n,1),sizeof(*items));
    const char **available=calloc(MAX(m,1),sizeof(*available));
    if(items && available){
        for(NSUInteger i=0;i<n;i++)items[i]=(ghostty_clipboard_content_s){
            clip.types[i].UTF8String,clip.data[i].bytes?:"",clip.data[i].length};
        for(NSUInteger i=0;i<m;i++)available[i]=clip.available[i].UTF8String;
        ghostty_clipboard_complete_s payload={items,n,available,m,confirmed,remember&&clip.canRemember};
        ghostty_surface_complete_clipboard_request(v.surface,&payload,clip.state);
    }else ghostty_surface_deny_clipboard_request(v.surface,clip.state);
    free(items);free(available);
}
static ghostty_clipboard_read_result_e readClip(void *u,ghostty_clipboard_e location,void *state,
 const char *const *mimes,size_t count,bool list){
    WBTerminal *v=(__bridge WBTerminal *)u;
    if(!v.surface||location==GHOSTTY_CLIPBOARD_PRIMARY)return GHOSTTY_CLIPBOARD_READ_UNSUPPORTED;
    NSPasteboard *pb=location==GHOSTTY_CLIPBOARD_STANDARD?filePasteboard():wbSelectionBoard();
    NSInteger generation=pb.changeCount;
    NSMutableArray *types=[NSMutableArray array],*values=[NSMutableArray array];
    for(size_t i=0;i<count;i++){
        NSString *mime=[NSString stringWithUTF8String:mimes[i]];
        if(!mime.length||[types containsObject:mime])continue;
        NSData *value=nil;
        if([mime isEqual:@"text/plain"])value=[wbPasteText(pb,NO) dataUsingEncoding:NSUTF8StringEncoding];
        else if([mime isEqual:@"text/uri-list"])value=[wbPasteText(pb,YES) dataUsingEncoding:NSUTF8StringEncoding];
        else value=[pb dataForType:wbPasteType(mime)];
        if(value){[types addObject:mime];[values addObject:value];}
    }
    if(!types.count&&!list)return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE;
    WBClip *clip=[WBClip new];
    clip.types=types;clip.data=values;clip.state=state;
    if(list)clip.available=wbAvailable(pb);
    if(generation!=pb.changeCount)return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE;
    wbComplete(v,clip,NO,NO);
    return GHOSTTY_CLIPBOARD_READ_STARTED;
}
// A window can present only one clipboard sheet. A newer request on the
// same surface replaces the snapshot, never the authority to accept it.
static NSMapTable<NSWindow *,WBTerminal *> *wbReviewOwners;
static void wbOffer(WBTerminal *v,WBClip *clip){
    if(!v.surface)return;
    WBTerminal *owner=v.window?[wbReviewOwners objectForKey:v.window]:nil;
    if(!clip||v.exited||!v.window||(owner&&owner!=v)){
        if(clip.state)ghostty_surface_deny_clipboard_request(v.surface,clip.state);
        return;
    }
    WBClip *previous=v.clip;
    clip.pid=ghostty_surface_foreground_pid(v.surface);
    clip.token=++wbNextClip;
    v.clip=clip;
    if(previous.state)ghostty_surface_deny_clipboard_request(v.surface,previous.state);
    if(!owner&&!v.bell&&!wbFocused(v))wbRing(v);
}
bool wb_clip_claim(void *ptr,uint64_t token){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSWindow *window=v.window;
    if(!window||!v.surface||!v.clip||v.clip.token!=token||window.attachedSheet)return false;
    if(!testing && (!window.keyWindow || !wbFocused(v)))return false;
    if(!wbReviewOwners)wbReviewOwners=[NSMapTable weakToWeakObjectsMapTable];
    WBTerminal *owner=[wbReviewOwners objectForKey:window];
    if(owner&&owner!=v)return false;
    [wbReviewOwners setObject:v forKey:window];
    if(v.cursorHidden)[NSCursor setHiddenUntilMouseMoves:NO];
    return true;
}
static void wbReviewEnded(WBTerminal *v){
    for(NSWindow *window in wbReviewOwners.keyEnumerator.allObjects){
        if([wbReviewOwners objectForKey:window]!=v)continue;
        [wbReviewOwners removeObjectForKey:window];
        if(v.cursorHidden){
            __weak WBTerminal *weak=v;
            dispatch_async(dispatch_get_main_queue(),^{
                WBTerminal *surface=weak;
                if(surface.cursorHidden && wbFocused(surface) && !surface.clip)[NSCursor setHiddenUntilMouseMoves:YES];
            });
        }
    }
}
static void confirmClip(void *u,const ghostty_clipboard_confirm_s *payload,
 void *state,ghostty_clipboard_request_e reason){
    WBTerminal *v=(__bridge WBTerminal *)u;
    WBClip *clip=wbSnapshot(payload->contents,payload->contents_len);
    if(!clip||reason==GHOSTTY_CLIPBOARD_REQUEST_LIST){
        if(v.surface)ghostty_surface_deny_clipboard_request(v.surface,state);
        return;
    }
    clip.state=state;clip.reason=reason;clip.canRemember=payload->can_remember;
    NSMutableArray *available=[NSMutableArray array];
    for(size_t i=0;i<payload->available_len;i++){
        NSString *mime=[NSString stringWithUTF8String:payload->available[i]];
        if(mime)[available addObject:mime];
    }
    clip.available=available;
    wbOffer(v,clip);
}
static void wbWriteSnapshot(WBClip *clip){
    NSPasteboardItem *item=[NSPasteboardItem new];
    for(NSUInteger i=0;i<clip.types.count;i++)
        [item setData:clip.data[i] forType:wbPasteType(clip.types[i])];
    if(!item.types.count)return;
    NSPasteboard *pb=clip.location==GHOSTTY_CLIPBOARD_SELECTION?wbSelectionBoard():filePasteboard();
    [pb clearContents];[pb writeObjects:@[item]];
}
static void writeClip(void *u,ghostty_clipboard_e location,const ghostty_clipboard_content_s *items,size_t count,bool confirm){
    if(!count||location==GHOSTTY_CLIPBOARD_PRIMARY)return;
    WBClip *clip=wbSnapshot(items,count);
    if(!clip)return;
    clip.location=location;
    if(!confirm){wbWriteSnapshot(clip);return;}
    clip.reason=GHOSTTY_CLIPBOARD_REQUEST_OSC_52_WRITE;
    wbOffer((__bridge WBTerminal *)u,clip);
}
bool wb_clip_finish(void *ptr,uint64_t token,bool allow,bool remember){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    WBClip *clip=v.clip;
    if(!clip||clip.token!=token||!v.surface)return false;
    v.clip=nil;
    wbReviewEnded(v);
    if(allow)allow=!v.exited && clip.pid && clip.pid==ghostty_surface_foreground_pid(v.surface)
       && !(clip.reason==GHOSTTY_CLIPBOARD_REQUEST_PASTE && v.locked);
    if(!allow){
        if(clip.state)ghostty_surface_deny_clipboard_request(v.surface,clip.state);
    }else if(clip.state)wbComplete(v,clip,YES,remember);
    else wbWriteSnapshot(clip);
    return allow;
}
uint64_t wb_clip_token(void *ptr){return [(__bridge WBTerminal *)ptr clip].token;}
void wb_clip_preview(void *ptr,void *out,void (*receive)(void*,int,bool,const char*,const void*,size_t)){
    WBClip *clip=[(__bridge WBTerminal *)ptr clip];
    if(!clip)return;
    for(NSUInteger i=0;i<clip.types.count;i++)
        receive(out,clip.reason,clip.canRemember,clip.types[i].UTF8String,clip.data[i].bytes,clip.data[i].length);
    for(NSString *mime in clip.available)receive(out,clip.reason,clip.canRemember,mime.UTF8String,NULL,0);
}
#ifdef WB_FIXTURES
// Supply a private pasteboard to the same destination methods Finder uses.
// The drag source never writes to the system's general or drag pasteboard.
@interface WBTerminalFixtureDrag:NSObject
@property(nonatomic,strong) NSPasteboard *draggingPasteboard;
@end
@implementation WBTerminalFixtureDrag
@end
static BOOL wbCheckDropAfterComposition(WBTerminal *v,id<NSDraggingInfo> sender){
    [v setMarkedText:@"pin" selectedRange:NSMakeRange(3,0) replacementRange:NSMakeRange(NSNotFound,0)];
    BOOL composing=v.hasMarkedText && [v draggingEntered:sender]==NSDragOperationNone;
    NSRange replacement=NSMakeRange(NSNotFound,0);
    [v insertText:@"" replacementRange:replacement];
    BOOL cancelled=!v.hasMarkedText && [v draggingEntered:sender]==NSDragOperationCopy;
    [v draggingExited:sender];
    unichar lead=0xd83d;
    [v insertText:[NSString stringWithCharacters:&lead length:1] replacementRange:replacement];
    BOOL pending=v.leadSurrogate==lead && [v draggingEntered:sender]==NSDragOperationNone;
    [v unmarkText];
    BOOL resumed=!v.leadSurrogate && [v draggingEntered:sender]==NSDragOperationCopy;
    fprintf(stderr,"Terminal drop marked=%d cancelled=%d pending=%d resumed=%d\n",composing,cancelled,pending,resumed);
    return composing && cancelled && pending && resumed;
}

bool wb_test_terminal_drop(void *ptr,int step,const char *root){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !getenv("WB_DROP_TEST") || !v.window || !v.surface || !root)return false;
    if(step==13){
        BOOL locked=v.locked;
        v.locked=NO;
        return locked;
    }
    if(step>=32){
        NSWindow *w=v.window;
        if(!NSApp.active || !w.keyWindow || v.hiddenOrHasHiddenAncestor)return false;
        if(step==36 || step==41){
            NSUInteger count=step==36?0:1;
            fprintf(stderr,"Terminal press step=%d focused=%d presses=%lu releases=%lu\n",step,
                w.firstResponder==v,v.leftPressCount,v.leftReleaseCount);
            return w.firstResponder==v && v.leftPressCount==count && v.leftReleaseCount==count;
        }
        if(step==32){
            if(w.firstResponder==v)return false;
            v.leftPressCount=0;
            v.leftReleaseCount=0;
        }
        NSPoint location=[v convertPoint:NSMakePoint(NSMidX(v.bounds),NSMidY(v.bounds)) toView:nil];
        for(NSInteger i=0;i<2;i++){
            NSEvent *event=[NSEvent mouseEventWithType:i?NSEventTypeLeftMouseUp:NSEventTypeLeftMouseDown
                location:location modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                windowNumber:w.windowNumber context:nil eventNumber:0 clickCount:1 pressure:i?0:1];
            [NSApp postEvent:event atStart:NO];
        }
        return true;
    }
    NSString *prefix=@(getenv("WB_DROP_TEST"));
    if(![prefix hasPrefix:@"WB-Drop-"] || ![[NSUUID alloc] initWithUUIDString:[prefix substringFromIndex:8]])return false;
    NSPasteboard *pb=step==10?[NSPasteboard pasteboardWithUniqueName]:
        [NSPasteboard pasteboardWithName:[prefix stringByAppendingFormat:@"-%d",step]];
    @try {
        WBTerminalFixtureDrag *drag=[WBTerminalFixtureDrag new];
        drag.draggingPasteboard=pb;
        id<NSDraggingInfo> sender=(id<NSDraggingInfo>)drag;
        if(step==5){
            NSArray<NSPasteboardType> *types=v.registeredDraggedTypes;
            if(![types containsObject:NSPasteboardTypeString] || ![types containsObject:NSPasteboardTypeFileURL])return false;
            NSArray *urls=[pb readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}];
            if(urls.count!=2)return false;
            for(NSURL *url in urls){
                if(![[NSString stringWithContentsOfURL:url encoding:NSUTF8StringEncoding error:nil] isEqual:url.lastPathComponent])return false;
            }
            NSString *text=wbPasteText(pb,NO);
            if(![text containsString:@"drag\\ 1\\?.md "] || ![text hasSuffix:@"二\\(2\\).txt"])return false;
        }else if(step==10){
            if([v draggingEntered:sender]!=NSDragOperationNone)return false;
            [pb setString:@"BLOCKED" forType:NSPasteboardTypeString];
            v.locked=YES;
            BOOL locked=[v draggingEntered:sender]==NSDragOperationNone;
            v.locked=NO;
            if(!locked || !wbCheckDropAfterComposition(v,sender))return false;
            v.dropProcess=UINT64_MAX;
            BOOL stale=[v draggingUpdated:sender]==NSDragOperationNone && ![v performDragOperation:sender];
            if(!stale || [v draggingEntered:sender]!=NSDragOperationCopy || ![v performDragOperation:sender])return false;
            // Change the state after accepting the drop but before delivery.
            v.locked=YES;
            return true;
        }
        fprintf(stderr,"Terminal drop external=%d\n",step);
        BOOL accepted=[v draggingEntered:sender]==NSDragOperationCopy &&
            [v draggingUpdated:sender]==NSDragOperationCopy && [v performDragOperation:sender];
        [pb clearContents];
        [pb setString:@"REPLACED" forType:NSPasteboardTypeString];
        return accepted;
    } @finally {
        if(step==10)[pb releaseGlobally];
    }
}
bool wb_clip_fixture(void *ptr,int step){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing||!v.surface)return false;
    NSPasteboard *pb=filePasteboard();
    if(step==15){
        NSPasteboard *selection=wbSelectionBoard();
        if(selection==pb || [selection.name isEqual:pb.name])return false;
        NSInteger generation=pb.changeCount;
        const char sample[]="选区😀e\xCC\x81";
        const char html[]="<strong>Selection</strong>";
        ghostty_clipboard_content_s items[]={
            {"text/plain",sample,sizeof(sample)-1},
            {"text/html",html,sizeof(html)-1}
        };
        writeClip(ptr,GHOSTTY_CLIPBOARD_SELECTION,items,2,false);
        BOOL ok=[wbPasteText(selection,NO) isEqual:[NSString stringWithUTF8String:sample]] &&
            [[selection dataForType:NSPasteboardTypeHTML] isEqual:[NSData dataWithBytes:html length:sizeof(html)-1]] &&
            [wbAvailable(selection) containsObject:@"text/html"] && generation==pb.changeCount;
        [selection clearContents];
        if(ok)fprintf(stderr,"Selection representations=2 private=true standard_unchanged=true\n");
        return ok;
    }
    if(step==10||step==11){
        if(step==11)[pb clearContents];
        ghostty_surface_text(v.surface,"!write!",7);
        return true;
    }
    if(step==12)return [[pb stringForType:NSPasteboardTypeString] isEqual:@"WB_WRITE"];
    if(step>=7&&step<=9){
        if(step==7){
            [pb clearContents];
            [pb setString:@"WB_PRIVATE" forType:NSPasteboardTypeString];
        }
        if(step==9){
            NSBitmapImageRep *rep=[[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:8 pixelsHigh:8
                bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
            if(!rep.bitmapData)return false;
            memset(rep.bitmapData,255,rep.bytesPerRow*8);
            [pb clearContents];
            [pb setData:[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] forType:NSPasteboardTypePNG];
        }
        ghostty_surface_text(v.surface,step==9?"!png!":"!read!",step==9?5:6);
        return true;
    }
    if(step==0){
        [pb clearContents];
        [pb writeObjects:@[[NSURL fileURLWithPath:@"/tmp/测试 路径(1).md"]]];
        return [wbPasteText(pb,NO) isEqual:@"/tmp/测试\\ 路径\\(1\\).md"] &&
            [wbPasteText(pb,YES) hasSuffix:@"\r\n"] &&
            [wbAvailable(pb) containsObject:@"text/uri-list"];
    }
    if(step==1||step==2){
        [pb clearContents];
        [pb setString:step==1?@"WB_DENIED\n第一行":@"WB_ALLOWED\n第二行" forType:NSPasteboardTypeString];
        bool handled=ghostty_surface_binding_action(v.surface,"paste_from_clipboard",20);
        [pb clearContents];[pb setString:@"WB_REPLACED" forType:NSPasteboardTypeString];
        return handled && v.clip!=nil;
    }
    if(step==13||step==14){
        ghostty_clipboard_content_s item={"text/plain","WB_RENEWED",10};
        uint64_t old=v.clip.token;
        writeClip(ptr,GHOSTTY_CLIPBOARD_STANDARD,&item,1,true);
        if(step==14)return v.clip==nil;
        return old && v.clip && v.clip.token!=old;
    }
    if(step==3||step==4){
        ghostty_clipboard_content_s item={"text/plain","WB_REVIEWED",11};
        writeClip(ptr,GHOSTTY_CLIPBOARD_STANDARD,&item,1,true);
        if(step==3)v.clip.pid=UINT64_MAX;
        return v.clip!=nil;
    }
    return [[pb stringForType:NSPasteboardTypeString] isEqual:step==5?@"WB_REPLACED":@"WB_REVIEWED"];
}
#endif
