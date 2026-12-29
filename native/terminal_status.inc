#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
static uint32_t wbExitThreshold=250;
static BOOL wbWriteIO(NSData *snapshot,NSURL *url,NSError **error){
    return url.isFileURL && [snapshot writeToURL:url options:NSDataWritingAtomic error:error];
}
#ifdef WB_FIXTURES
static NSURL *wbExportTestFolder(void){
    if(!testing || !getenv("WB_EXPORT_TEST"))return nil;
    return [NSURL fileURLWithPath:[NSString stringWithUTF8String:getenv("WB_EXPORT_TEST")] isDirectory:YES];
}
static BOOL wbTestDestination(NSURL *url,NSURL *folder){
    if(!url.isFileURL || !folder.isFileURL)return NO;
    return [url.URLByDeletingLastPathComponent.URLByResolvingSymlinksInPath.path isEqualToString:folder.URLByResolvingSymlinksInPath.path]
        && [url.lastPathComponent isEqualToString:@"ghostty-terminal-io.txt"]
        && ![NSFileManager.defaultManager fileExistsAtPath:url.path];
}
static void wbTestPanel(NSSavePanel *panel,NSWindow *owner,NSURL *folder,BOOL confirm,unsigned n){
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,150*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        BOOL attached=owner.attachedSheet!=nil;
        BOOL ready=attached && wbTestDestination(panel.URL,folder) &&
            [panel.allowedContentTypes containsObject:UTTypePlainText] && panel.canCreateDirectories;
        if(!ready && n<14){wbTestPanel(panel,owner,folder,confirm,n+1);return;}
        fprintf(stderr,"Export sheet attached=%d ready=%d confirm=%d\n",attached,ready,confirm);
        if(!ready || !confirm){[panel cancel:nil];return;}
        NSWindow *sheet=owner.attachedSheet;
        NSButtonCell *button=sheet.defaultButtonCell;
        fprintf(stderr,"Export sheet default=%d local=%d\n",button!=nil,sheet==panel);
        if(button && button.enabled)[button performClick:nil];
        else [owner endSheet:sheet returnCode:NSModalResponseOK];
    });
}
#endif
static bool wbExportIO(WBTerminal *v,ghostty_action_export_terminal_io_s info){
    NSWindow *window=v.window;
    if(!window || !v.surface || (info.len && !info.contents))return false;
    NSData *snapshot=[NSData dataWithBytes:info.contents length:info.len];
#ifdef WB_FIXTURES
    NSURL *testFolder=wbExportTestFolder();
    if(testing && !testFolder){v.testExport=snapshot;return true;}
    BOOL confirm=testFolder && v.testExport!=nil;
    if(testFolder)v.testExport=snapshot;
#endif
    __weak WBTerminal *weak=v;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!weak.surface || weak.window!=window || window.attachedSheet)return;
        NSSavePanel *panel=[NSSavePanel savePanel];
        panel.allowedContentTypes=@[UTTypePlainText];
        panel.canCreateDirectories=YES;
        panel.nameFieldStringValue=@"ghostty-terminal-io.txt";
#ifdef WB_FIXTURES
        if(testFolder)panel.directoryURL=testFolder;
#endif
        [panel beginSheetModalForWindow:window completionHandler:^(NSModalResponse result){
#ifdef WB_FIXTURES
            if(testFolder){
                if(!confirm && result==NSModalResponseCancel && ![NSFileManager.defaultManager fileExistsAtPath:
                        [testFolder URLByAppendingPathComponent:@"ghostty-terminal-io.txt"].path])
                    fprintf(stderr,"Export sheet cancelled=1 untouched=1\n");
                if(!confirm || !wbTestDestination(panel.URL,testFolder))return;
            }
#endif
            if(result!=NSModalResponseOK || !panel.URL)return;
            NSURL *url=panel.URL;
            dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
                NSError *error=nil;
                if(!wbWriteIO(snapshot,url,&error) && error)
                    dispatch_async(dispatch_get_main_queue(),^{[NSApp presentError:error];});
            });
        }];
#ifdef WB_FIXTURES
        if(testFolder)wbTestPanel(panel,window,testFolder,confirm,0);
#endif
    });
    return true;
}
static bool wbChildExited(WBTerminal *v,ghostty_surface_message_childexited_s info){
    if(!v.surface)return false;
    if(v.servicePane)return true;
    if(!v.window || !info.timetime_ms)return false;
    v.exitTime=info.timetime_ms;
    v.exitCode=info.exit_code;
    v.exitThreshold=wbExitThreshold;
    return true;
}
void wb_exit_duration(uint64_t ms,bool natural,void *output,void (*receive)(void *,const uint8_t *,size_t)){
    @autoreleasepool {
        NSMeasurementFormatter *formatter=[NSMeasurementFormatter new];
        formatter.unitOptions=natural?NSMeasurementFormatterUnitOptionsNaturalScale:NSMeasurementFormatterUnitOptionsProvidedUnit;
        formatter.locale=[NSLocale localeWithLocaleIdentifier:@"en_US"];
        NSMeasurement *duration=[[NSMeasurement alloc] initWithDoubleValue:(double)ms unit:NSUnitDuration.milliseconds];
        NSData *utf8=[[formatter stringFromMeasurement:duration] dataUsingEncoding:NSUTF8StringEncoding];
        if(utf8.length)receive(output,utf8.bytes,utf8.length);
    }
}
void wb_overlay_colors(void *ptr,uint32_t *out) {
    NSAppearance *appearance=[(__bridge NSView *)ptr effectiveAppearance];
    [appearance performAsCurrentDrawingAppearance:^{
        out[0]=wbPackedColor(NSColor.labelColor);
        out[1]=wbPackedColor(NSColor.windowBackgroundColor);
        out[2]=wbPackedColor(NSColor.systemRedColor);
    }];
}
void wb_mark_service(void *ptr){
    [(__bridge WBTerminal *)ptr setServicePane:YES];
}
bool wb_terminal_status(void *ptr,uint64_t *values){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(v.exitTime){
        values[0]=v.exitTime;values[1]=v.exitCode;values[2]=v.exitThreshold;
        if(v.surface)values[3]=round(ghostty_surface_size(v.surface).cell_height_px/MAX(1,v.window.backingScaleFactor));
    }
    return v.unhealthy;
}
#ifdef WB_FIXTURES
bool wb_fixture_unhealthy(void *ptr,bool unhealthy){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !getenv("WB_KEY_BADGE") || !v.surface)return false;
    v.unhealthy=unhealthy;
    return true;
}
bool wb_test_export(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing)return false;
    char bytes[]="ab\0导出";
    NSData *original=[NSData dataWithBytes:bytes length:sizeof(bytes)-1];
    if(!wbExportIO(v,(ghostty_action_export_terminal_io_s){.contents=bytes,.len=sizeof(bytes)-1}))return false;
    bytes[0]='X';
    if(wbExportTestFolder())return [v.testExport isEqual:original];
    NSURL *url=[[NSURL fileURLWithPath:NSTemporaryDirectory()]URLByAppendingPathComponent:NSUUID.UUID.UUIDString];
    NSError *error=nil;
    BOOL written=wbWriteIO(v.testExport,url,&error);
    BOOL ok=written && [[NSData dataWithContentsOfURL:url]isEqual:original];
    if(written)[NSFileManager.defaultManager removeItemAtURL:url error:nil];
    v.testExport=nil;
    return ok;
}
#endif

static uint32_t wbSplitColors[3];
static double wbSplitOpacity;
static uint32_t wbTerminalColor(ghostty_config_t cfg,const char *key,uint32_t fallback){
    ghostty_config_color_s c={0};
    if(!ghostty_config_get(cfg,&c,key,strlen(key)))return fallback;
    return (c.r<<16)|(c.g<<8)|c.b;
}
static void wbReadSplitColors(ghostty_config_t cfg){
    wbSplitColors[0]=wbTerminalColor(cfg,"background",0x181b21);
    wbSplitColors[1]=wbTerminalColor(cfg,"split-divider-color",UINT32_MAX);
    wbSplitColors[2]=wbTerminalColor(cfg,"unfocused-split-fill",wbSplitColors[0]);
    wbSplitOpacity=0.85;
    ghostty_config_get(cfg,&wbSplitOpacity,"unfocused-split-opacity",strlen("unfocused-split-opacity"));
}
double wb_split_colors(uint32_t *values){
    memcpy(values,wbSplitColors,sizeof(wbSplitColors));
    return wbSplitOpacity;
}
uint32_t wb_surface_bg(void *ptr){
    WBTerminal *view=(__bridge WBTerminal *)ptr;
    return view.surfaceBackground?(view.surfaceBackground&0xffffff):wbSplitColors[0];
}
static uint8_t wbHandleMode;
uint8_t wb_grab_handle(void *ptr,bool split){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.window || !v.surface || !wbHandleMode)return 0;
    if(wbHandleMode==2)return 2;
    if(!split && (v.window.styleMask&NSWindowStyleMaskFullScreen))return 0;
    if(v.cursorHidden)return 1;
    NSPoint p=[v convertPoint:v.window.mouseLocationOutsideOfEventStream fromView:nil];
    return NSPointInRect(p,v.bounds) && p.y>=NSMaxY(v.bounds)-MAX(12,NSHeight(v.bounds)*0.2)?2:1;
}
