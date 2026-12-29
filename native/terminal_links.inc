#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
static NSPasteboard *filePasteboard(void);
extern void wb_classify_link(const uint8_t *,size_t,uint8_t,const char *,void *,void (*)(void *,uint8_t,const char *,const char *));
#include "terminal_link_alert.inc"
static void wbStoreLink(void *ptr,uint8_t decision,const char *url,const char *display){
    WBTerminalLink *result=(__bridge WBTerminalLink *)ptr;
    result.display=[NSString stringWithUTF8String:display];
    result.decision=decision;
    if(decision>=4)return;
    NSURL *target=[NSURL URLWithString:[NSString stringWithUTF8String:url]];
    if(!target.scheme.length){result.decision=4;return;}
    if(decision==2 || decision==3){
        if(!target.isFileURL){result.decision=4;return;}
        NSDictionary *values=[target resourceValuesForKeys:@[NSURLContentTypeKey,NSURLIsRegularFileKey,NSURLIsDirectoryKey,NSURLIsExecutableKey] error:NULL];
        if(![values[NSURLIsRegularFileKey] boolValue] && ![values[NSURLIsDirectoryKey] boolValue]){result.decision=7;return;}
        UTType *type=values[NSURLContentTypeKey];
        if(([type isKindOfClass:UTType.class] && ([type conformsToType:UTTypeApplication] || [type conformsToType:UTTypeExecutable] || [type conformsToType:UTTypeScript])) ||
           ([values[NSURLIsRegularFileKey] boolValue] && [values[NSURLIsExecutableKey] boolValue])){
            result.decision=8;
            return;
        }
    }
    result.url=target;
}
static WBTerminalLink *wbResolveLink(NSData *bytes,uint8_t kind,NSString *cwd){
    WBTerminalLink *result=[WBTerminalLink new];
    result.decision=4;
    result.display=@"";
    wb_classify_link(bytes.bytes,bytes.length,kind,(cwd ?: NSHomeDirectory()).fileSystemRepresentation,(__bridge void *)result,wbStoreLink);
    return result;
}
static void wbOpenTerminalLink(WBTerminal *owner,ghostty_action_open_url_s action){
    if(!owner || !action.url || !action.len || action.len>1024*1024)return;
    NSData *bytes=[NSData dataWithBytes:action.url length:action.len];
    NSString *cwd=owner.reportedDirectory ?: owner.startingDirectory;
    uint8_t kind=action.kind;
    __weak WBTerminal *weak=owner;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
        WBTerminalLink *target=wbResolveLink(bytes,kind,cwd);
        dispatch_async(dispatch_get_main_queue(),^{
            WBTerminal *view=weak;
            if(!view.surface || !view.window || testing)return;
            if(target.decision==1 || target.decision>=4){
                if(view.window.attachedSheet || !view.window.visible){NSBeep();return;}
                NSAlert *alert=wbLinkAlert(target);
                [alert beginSheetModalForWindow:view.window completionHandler:^(NSModalResponse response){
                    if(weak.surface)wbFinishLink(target,response);
                }];
                return;
            }
            if(!target.url)return;
            if(target.decision==3){
                NSWorkspace *workspace=NSWorkspace.sharedWorkspace;
                UTType *type=[UTType typeWithFilenameExtension:target.url.pathExtension];
                NSURL *editor=type?[workspace URLForApplicationToOpenContentType:type]:nil;
                if(!editor)editor=[workspace URLForApplicationToOpenContentType:UTTypePlainText];
                if(editor){
                    [workspace openURLs:@[target.url] withApplicationAtURL:editor configuration:NSWorkspaceOpenConfiguration.configuration completionHandler:^(NSRunningApplication *app,NSError *error){
                        if(error)dispatch_async(dispatch_get_main_queue(),^{[NSApp presentError:error];});
                    }];
                    return;
                }
            }
            [NSWorkspace.sharedWorkspace openURL:target.url];
        });
    });
}
#ifdef WB_FIXTURES
static bool wbFixtureLinks(void){
    WBTerminalLink *(^check)(NSString *)=^WBTerminalLink *(NSString *raw){
        return wbResolveLink([raw dataUsingEncoding:NSUTF8StringEncoding],GHOSTTY_ACTION_OPEN_URL_KIND_OSC8,@"/");
    };
    WBTerminalLink *bundle=check(NSBundle.mainBundle.bundleURL.absoluteString);
    WBTerminalLink *info=check([NSBundle.mainBundle.bundleURL URLByAppendingPathComponent:@"Contents/Info.plist"].absoluteString);
    WBTerminalLink *hidden=check(@"https://example.org/\u200B");
    WBTerminalLink *custom=check(@"workbench-fixture://sample");
    NSString *exact=@"wblinktest://fixture/a//b/../c?x=1";
    WBTerminalLink *preserved=check(exact);
    WBTerminalLink *denied=check(@"file:///Volumes/test/a/../文档?x=1");
    NSAlert *blocked=wbLinkAlert(hidden);
    NSAlert *confirm=wbLinkAlert(custom);
    BOOL ok=testing && bundle.decision==8 && !bundle.url && info.decision==2 && info.url.isFileURL &&
        preserved.decision==1 && [preserved.url.absoluteString isEqual:exact] && [preserved.display isEqual:exact] &&
        denied.decision==4 && !denied.url && [denied.display isEqual:@"/Volumes/test/文档"] &&
        check(@"https://example.org/").decision==0 && check(@"file://remote/path").decision==4 &&
        custom.decision==1 && hidden.decision==5 && [hidden.display containsString:@"\\u{200B}"] &&
        blocked.buttons.count==2 && confirm.buttons.count==2 &&
        NSEqualSizes(blocked.accessoryView.frame.size,NSMakeSize(480,96)) &&
        [[(NSScrollView *)confirm.accessoryView documentView] isKindOfClass:NSTextView.class];
    fprintf(stderr,"Links bundle=%u plist=%u confirm=%u invisible=%u alerts=%d\n",bundle.decision,info.decision,custom.decision,hidden.decision,ok);
    return ok;
}
#endif
