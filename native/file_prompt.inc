// Open AppKit's application-modal alerts from a fresh main run-loop turn.
// The caller owns a ticket and can retire it when the project is closed.
@interface WBFilePrompt : NSObject
@property(nonatomic,strong) NSAlert *alert;
@property(nonatomic,copy) NSString *value;
@property(nonatomic) BOOL done, trash;
#ifdef WB_FIXTURES
@property(nonatomic,copy) NSString *answer,*snapshot,*initial;
@property(nonatomic) BOOL scripted,valid;
#endif
@end
@implementation WBFilePrompt
@end
#ifdef WB_FIXTURES
void wb_fixture_screenshot(void *,const char *);
bool wb_fixture_pending(void);
bool wb_fixture_file_answer(void *ptr,const char *value,const char *snapshot){
    WBFilePrompt *request=(__bridge WBFilePrompt *)ptr;
    if(!testing || !request || request.done || request.alert || request.scripted)return false;
    request.answer=value?[NSString stringWithUTF8String:value]:nil;
    request.snapshot=snapshot?[NSString stringWithUTF8String:snapshot]:nil;
    request.scripted=YES;
    return true;
}
static NSTimer *wbFilePromptTest(WBFilePrompt *request,NSTextField *field){
    __block NSUInteger ticks=0;
    NSTimer *timer=[NSTimer timerWithTimeInterval:.075 repeats:YES block:^(NSTimer *t){
        if(request.done || ticks++>130){
            [t invalidate];
            if(NSApp.modalWindow==request.alert.window)[NSApp abortModal];
            return;
        }
        NSAlert *alert=request.alert;
        if(NSApp.modalWindow!=alert.window || !alert.window.visible)return;
        if(ticks==1) {
            NSButton *first=alert.buttons.firstObject,*second=alert.buttons.lastObject;
            BOOL valid=alert.buttons.count==2 && first.hasDestructiveAction==NO;
            if(request.trash){
                valid=valid && second.hasDestructiveAction && second.keyEquivalent.length==0 &&
                    [first.keyEquivalent isEqual:@"\e"] && !alert.accessoryView;
            }else{
                valid=valid && !second.hasDestructiveAction && [second.keyEquivalent isEqual:@"\e"] &&
                    field==alert.accessoryView && field.currentEditor &&
                    [field.stringValue isEqual:request.initial] && field.accessibilityLabel.length &&
                    field.frame.size.width>=289 && field.frame.size.height>=22;
            }
            request.valid=valid;
            fprintf(stderr,"File dialog trash=%d valid=%d first_responder=%d size=%.0fx%.0f\n",
                request.trash,valid,field.currentEditor!=nil,field.frame.size.width,field.frame.size.height);
            if(request.snapshot)wb_fixture_screenshot((__bridge void *)alert.window.contentView,request.snapshot.UTF8String);
            return;
        }
        if(wb_fixture_pending())return;
        [t invalidate];
        if(!request.valid){[NSApp abortModal];return;}
        if(field && request.answer){
            NSText *editor=field.currentEditor;
            [editor setSelectedRange:NSMakeRange(0,editor.string.length)];
            [editor replaceCharactersInRange:editor.selectedRange withString:request.answer];
            [alert.window makeFirstResponder:nil];
            if(![field.stringValue isEqual:request.answer]){[NSApp abortModal];return;}
        }
        [alert.buttons[(request.answer!=nil)==request.trash?1:0] performClick:nil];
    }];
    [NSRunLoop.mainRunLoop addTimer:timer forMode:NSModalPanelRunLoopMode];
    return timer;
}
#endif
void *wb_file_prompt(void *host,const char *title,const char *initial,const char *placeholder,const char *ok,const char *cancel){
    __weak NSWindow *owner=[(__bridge NSView *)host window];
    if(!owner.visible || owner.attachedSheet || NSApp.modalWindow)return NULL;
    WBFilePrompt *ticket=[WBFilePrompt new];
    ticket.trash=initial==NULL;
    NSString *message=[NSString stringWithUTF8String:title];
    NSString *before=initial?[NSString stringWithUTF8String:initial]:nil;
    NSString *hint=[NSString stringWithUTF8String:placeholder];
    NSString *accept=[NSString stringWithUTF8String:ok],*dismiss=[NSString stringWithUTF8String:cancel];
    [NSTimer scheduledTimerWithTimeInterval:.001 repeats:NO block:^(NSTimer *sender){
        if(ticket.done)return;
        if(!owner.visible || owner.attachedSheet || NSApp.modalWindow){ticket.done=YES;return;}
        NSAlert *alert=[NSAlert new];
        ticket.alert=alert;
        alert.messageText=message;
        NSTextField *field=nil;
        if(ticket.trash){
            [alert addButtonWithTitle:dismiss].keyEquivalent=@"\e";
            NSButton *move=[alert addButtonWithTitle:accept];
            move.keyEquivalent=@"";
            move.hasDestructiveAction=YES;
        }else{
            field=[[NSTextField alloc] initWithFrame:NSMakeRect(0,0,290,24)];
            field.stringValue=before;
            field.placeholderString=hint;
            field.accessibilityLabel=hint;
            alert.accessoryView=field;
            [alert addButtonWithTitle:accept];
            [alert addButtonWithTitle:dismiss].keyEquivalent=@"\e";
            alert.window.initialFirstResponder=field;
        }
#ifdef WB_FIXTURES
        NSTimer *script=nil;
        if(testing){
            if(!ticket.scripted){ticket.done=YES;ticket.alert=nil;return;}
            ticket.initial=before;
            script=wbFilePromptTest(ticket,field);
        }
#endif
        NSModalResponse code=[alert runModal];
#ifdef WB_FIXTURES
        [script invalidate];
#endif
        if(!ticket.done && owner.visible && code==(ticket.trash?NSAlertSecondButtonReturn:NSAlertFirstButtonReturn))
            ticket.value=field?field.stringValue:@"";
        ticket.done=YES;
        ticket.alert=nil;
    }];
    return (__bridge_retained void *)ticket;
}
bool wb_file_prompt_poll(void *ptr,void *output,void (*receive)(void *,const uint8_t *,size_t)){
    WBFilePrompt *ticket=(__bridge WBFilePrompt *)ptr;
    if(!ticket.done)return false;
    if(ticket.value){
        NSData *data=[ticket.value dataUsingEncoding:NSUTF8StringEncoding];
        if(data)receive(output,data.bytes,data.length);
    }
    return true;
}
void wb_file_prompt_end(void *ptr){
    WBFilePrompt *ticket=(__bridge WBFilePrompt *)ptr;
    ticket.done=YES;
    NSWindow *sheet=ticket.alert.window;
    if(sheet.sheetParent){
        dispatch_async(dispatch_get_main_queue(),^{
            if(sheet.sheetParent)[sheet.sheetParent endSheet:sheet returnCode:NSAlertSecondButtonReturn];
        });
    }else if(sheet && NSApp.modalWindow==sheet)[NSApp abortModal];
}

// The reference update is an attached sheet. Rust supplies the reviewed paths
// and rechecks their contents before writing anything after confirmation.
void *wb_reference_prompt(void *host,const char *title,const char *body,const char *paths,const char *confirm,const char *cancel){
    __weak NSWindow *owner=[(__bridge NSView *)host window];
    if(!owner.visible || owner.attachedSheet || NSApp.modalWindow)return NULL;
    WBFilePrompt *ticket=[WBFilePrompt new];
    NSAlert *alert=[NSAlert new];
    alert.messageText=[NSString stringWithUTF8String:title];
    alert.informativeText=[NSString stringWithUTF8String:body];
    NSScrollView *scroll=[[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,420,130)];
    NSTextView *list=[[NSTextView alloc] initWithFrame:scroll.bounds];
    list.editable=NO;
    list.verticallyResizable=YES;
    list.string=[NSString stringWithUTF8String:paths];
    scroll.documentView=list;
    scroll.hasVerticalScroller=YES;
    alert.accessoryView=scroll;
    [alert addButtonWithTitle:[NSString stringWithUTF8String:confirm]];
    [alert addButtonWithTitle:[NSString stringWithUTF8String:cancel]].keyEquivalent=@"\e";
    dispatch_async(dispatch_get_main_queue(),^{
        if(ticket.done)return;
        if(!owner.visible || owner.attachedSheet || NSApp.modalWindow){ticket.done=YES;return;}
        ticket.alert=alert;
        [alert beginSheetModalForWindow:owner completionHandler:^(NSModalResponse response){
            if(!ticket.done && owner.visible && response==NSAlertFirstButtonReturn)ticket.value=@"";
            ticket.done=YES;
            ticket.alert=nil;
        }];
    });
    return (__bridge_retained void *)ticket;
}
#ifdef WB_FIXTURES
int wb_fixture_reference_prompt(void *ptr,const char *expected,const char *label,int op){
    WBFilePrompt *ticket=(__bridge WBFilePrompt *)ptr;
    NSAlert *alert=ticket.alert;
    if(!testing || !alert || !alert.window.visible || !alert.window.sheetParent ||
       alert.window.sheetParent.attachedSheet!=alert.window || ticket.done)return 0;
    if(op==0)return 1;
    if(![alert.accessoryView isKindOfClass:NSScrollView.class])return -1;
    NSScrollView *scroll=(NSScrollView *)alert.accessoryView;
    NSTextView *list=(NSTextView *)scroll.documentView;
    BOOL valid=[list isKindOfClass:NSTextView.class] && !list.editable && list.selectable && list.verticallyResizable &&
        scroll.hasVerticalScroller && fabs(scroll.frame.size.width-420)<1 && fabs(scroll.frame.size.height-130)<1 &&
        [list.string isEqual:[NSString stringWithUTF8String:expected]] && [alert.informativeText containsString:@" → "] &&
        [alert.buttons.lastObject.keyEquivalent isEqual:@"\e"] && alert.buttons.count==2;
    fprintf(stderr,"Reference sheet valid=%d editable=%d size=%.0fx%.0f action=%d\n",valid,list.editable,scroll.frame.size.width,scroll.frame.size.height,op);
    if(!valid)return -1;
    if(op==1 && label){wb_fixture_screenshot((__bridge void *)alert.window.contentView,label);return 1;}
    if(op!=2 && op!=3)return -1;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!ticket.done && ticket.alert==alert)[alert.buttons[op==2?1:0] performClick:nil];
    });
    return 1;
}
#endif
