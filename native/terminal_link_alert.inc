@interface WBTerminalLink:NSObject
@property(nonatomic) uint8_t decision;
@property(nonatomic,strong) NSURL *url;
@property(nonatomic,copy) NSString *display;
@end
@implementation WBTerminalLink
@end
static NSAlert *wbLinkAlert(WBTerminalLink *target){
    BOOL en=wb_english();
    NSAlert *alert=[NSAlert new];
    alert.alertStyle=NSAlertStyleWarning;
    alert.icon=[NSImage imageNamed:NSImageNameCaution];
    if(target.decision==1){
        NSURL *app=[NSWorkspace.sharedWorkspace URLForApplicationToOpenURL:target.url];
        NSString *handler=app?[NSString stringWithFormat:@"“%@”",app.URLByDeletingPathExtension.lastPathComponent]:@"the default application";
        alert.messageText=en?@"Open Link from Terminal Output?":@"打开终端输出中的链接？";
        // BASIC localizes titles and buttons, but uses the same explanation in both languages.
        alert.informativeText=[NSString stringWithFormat:@"This link will open in %@. Only continue if you recognize and trust the destination.",handler];
        // AppKit recognizes Cancel by its system-language title. Bind Escape
        // explicitly when the app and system languages differ.
        [alert addButtonWithTitle:en?@"Cancel":@"取消"].keyEquivalent=@"\033";
        [alert addButtonWithTitle:en?@"Open Link":@"打开链接"];
    }else{
        NSArray *reasons=@[@"The target is not an absolute URL with a scheme.",@"The target contains invisible or line-breaking characters.",@"The web target does not contain a valid host.",@"The local target does not exist or is not a regular file or directory.",@"Opening this local target could execute code."];
        alert.messageText=en?@"BASIC-R Blocked This Link":@"BASIC-R 已阻止此链接";
        alert.informativeText=reasons[target.decision>=4 && target.decision<=8?target.decision-4:0];
        [alert addButtonWithTitle:en?@"OK":@"确定"];
        [alert addButtonWithTitle:en?@"Copy Link":@"复制链接"];
    }
    NSScrollView *scroll=[[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,480,96)];
    scroll.borderType=NSBezelBorder;
    scroll.hasVerticalScroller=YES;
    scroll.autohidesScrollers=YES;
    NSTextView *field=[[NSTextView alloc] initWithFrame:scroll.contentView.bounds];
    field.editable=NO;
    field.selectable=YES;
    field.richText=NO;
    field.font=[NSFont monospacedSystemFontOfSize:NSFont.systemFontSize weight:NSFontWeightRegular];
    field.textContainerInset=NSMakeSize(6,6);
    field.textContainer.widthTracksTextView=YES;
    field.textContainer.containerSize=NSMakeSize(scroll.contentSize.width,CGFLOAT_MAX);
    field.string=target.display;
    scroll.documentView=field;
    alert.accessoryView=scroll;
    return alert;
}
static void wbFinishLink(WBTerminalLink *target, NSModalResponse response){
    if(response!=NSAlertSecondButtonReturn)return;
    if(target.decision==1){
        if(target.url)[NSWorkspace.sharedWorkspace openURL:target.url];
    }else if(target.decision>=4){
        NSPasteboard *pb=filePasteboard();
        [pb clearContents];
        [pb setString:target.display forType:NSPasteboardTypeString];
    }
}
