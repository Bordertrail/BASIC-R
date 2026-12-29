// Disposable receiver and sender, compiled into an isolated app and CLI.
// The receiver owns a one-off scheme, never an installed application's URL.
#import <AppKit/AppKit.h>
static NSPasteboard *board;
static NSPasteboard *filePasteboard(void){return board;}
static bool english=YES;
static bool wb_english(void){return english;}
#include "../native/terminal_link_alert.inc"

@interface WBReceiver : NSObject<NSApplicationDelegate>
@end
@implementation WBReceiver
-(void)applicationDidFinishLaunching:(NSNotification *)note{
    NSString *base=NSBundle.mainBundle.bundleURL.URLByDeletingLastPathComponent.path;
    [@"ready" writeToFile:[base stringByAppendingPathComponent:@"ready"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
    [NSTimer scheduledTimerWithTimeInterval:25 repeats:NO block:^(NSTimer *t){ [NSApp terminate:nil]; }];
}
-(void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls{
    NSString *base=NSBundle.mainBundle.bundleURL.URLByDeletingLastPathComponent.path;
    if(urls.count==1)[urls.firstObject.absoluteString writeToFile:[base stringByAppendingPathComponent:@"delivered"]
        atomically:YES encoding:NSUTF8StringEncoding error:nil];
    [NSApp terminate:nil];
}
@end

static BOOL choose(WBTerminalLink *target, NSUInteger index){
    NSAlert *alert=wbLinkAlert(target);
    NSScrollView *view=(NSScrollView *)alert.accessoryView;
    NSTextView *text=view.documentView;
    if(alert.buttons.count!=2 || !NSEqualSizes(view.frame.size,NSMakeSize(480,96)) ||
        ![text.string isEqual:target.display] || text.editable || !text.selectable || text.richText ||
        !text.font.isFixedPitch || !NSEqualSizes(text.textContainerInset,NSMakeSize(6,6)))return NO;
    BOOL opening=target.decision==1;
    NSString *title=opening?(english?@"Open Link from Terminal Output?":@"打开终端输出中的链接？"):
        (english?@"BASIC-R Blocked This Link":@"BASIC-R 已阻止此链接");
    NSString *explanation=opening?@"This link will open in “WBReceiver”. Only continue if you recognize and trust the destination.":
        @"The target contains invisible or line-breaking characters.";
    if(![alert.buttons[0].title isEqual:opening?(english?@"Cancel":@"取消"):(english?@"OK":@"确定")] ||
       ![alert.buttons[1].title isEqual:opening?(english?@"Open Link":@"打开链接"):(english?@"Copy Link":@"复制链接")] ||
       ![alert.messageText isEqual:title] || ![alert.informativeText isEqual:explanation]){
        fprintf(stderr,"unexpected test handler message=%s\n",alert.informativeText.UTF8String);
        return NO;
    }
    __block BOOL valid=NO;
    CFRunLoopPerformBlock(CFRunLoopGetMain(),(__bridge CFStringRef)NSModalPanelRunLoopMode,^{
        BOOL first=alert.window.defaultButtonCell==alert.buttons.firstObject.cell;
        BOOL cancelEscape=[alert.buttons.firstObject.keyEquivalent isEqual:@"\033"];
        valid=opening ? (cancelEscape && alert.window.defaultButtonCell!=alert.buttons.lastObject.cell) : first;
        fprintf(stderr,"decision=%d defaultFirst=%d defaultSecond=%d key1=%d key2=%d\n",target.decision,first,
            alert.window.defaultButtonCell==alert.buttons.lastObject.cell,
            alert.buttons.firstObject.keyEquivalent.length?[alert.buttons.firstObject.keyEquivalent characterAtIndex:0]:0,
            alert.buttons.lastObject.keyEquivalent.length?[alert.buttons.lastObject.keyEquivalent characterAtIndex:0]:0);
        if(opening && index==0){
            NSEvent *escape=[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:alert.window.windowNumber
                context:nil characters:@"\033" charactersIgnoringModifiers:@"\033" isARepeat:NO keyCode:53];
            if([alert.window performKeyEquivalent:escape])return;
            valid=NO;
        }
        [alert.buttons[index] performClick:nil];
    });
    NSModalResponse response=[alert runModal];
    if(!valid || response!=NSAlertFirstButtonReturn+index)return NO;
    wbFinishLink(target,response);
    return YES;
}

int main(int argc,const char **argv){
    @autoreleasepool{
        [NSApplication sharedApplication];
        if([NSBundle.mainBundle.bundleIdentifier hasPrefix:@"dev.rustworkbench.test.links."]){
            WBReceiver *receiver=[WBReceiver new];
            NSApp.delegate=receiver;
            [NSApp run];
            return 0;
        }
        if(argc!=2 || ![@(argv[1]) hasPrefix:@"wblinktest"])return 2;
        NSURL *app=[NSURL fileURLWithPath:[NSFileManager.defaultManager.currentDirectoryPath
            stringByAppendingPathComponent:@"WBReceiver.app"] isDirectory:YES];
        WBTerminalLink *link=[WBTerminalLink new];
        link.decision=1;
        link.display=[@(argv[1]) stringByAppendingString:@"://fixture/a//b/../c?x=1"];
        link.url=[NSURL URLWithString:link.display];
        NSWorkspace *workspace=NSWorkspace.sharedWorkspace;
        NSURL *handler=[workspace URLForApplicationToOpenURL:link.url];
        if(![handler.URLByResolvingSymlinksInPath.path isEqual:app.URLByResolvingSymlinksInPath.path]){
            fprintf(stderr,"Test handler registered=%d\n",handler!=nil);
            return 3;
        }
        board=[NSPasteboard pasteboardWithUniqueName];
        @try{
            WBTerminalLink *blocked=[WBTerminalLink new];
            blocked.decision=5;
            blocked.display=@"test\\u{200B}中文";
            for(NSNumber *language in @[@NO,@YES]){
                english=language.boolValue;
                [board clearContents];
                if(!choose(blocked,0) || [board stringForType:NSPasteboardTypeString])return 4;
                if(!choose(blocked,1) || ![[board stringForType:NSPasteboardTypeString] isEqual:blocked.display])return 5;
                if(!choose(link,0) || [NSFileManager.defaultManager fileExistsAtPath:@"delivered"])return 6;
                fprintf(stderr,"language=%s cancel=true blocked=true copy=true\n",english?"en":"zh");
            }
            if(![[workspace URLForApplicationToOpenURL:link.url].URLByResolvingSymlinksInPath.path
                    isEqual:app.URLByResolvingSymlinksInPath.path] || !choose(link,1))return 7;
            puts("Link alert safe_default=true selectable=true copy=true cancel=true confirm=true");
        }@finally{[board releaseGlobally];}
        return 0;
    }
}
