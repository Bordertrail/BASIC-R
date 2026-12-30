static bool wbQueueBinding(WBTerminal *v,NSString *binding){
    if(!binding||!v||!v.supportsHostActions||v.window.firstResponder!=v||v.hostActions.count>=64)return false;
    if(!v.hostActions)v.hostActions=[NSMutableArray array];
    [v.hostActions addObject:binding];
    wbWakeWindow(v.window);
    return true;
}
static char wbFindWake;
void wb_watch_terminal_find(void *host,void (^wake)(void)){
    NSWindow *window=[(__bridge NSView *)host window];
    if(window)objc_setAssociatedObject(window,&wbFindWake,wake,OBJC_ASSOCIATION_COPY_NONATOMIC);
}
// Call only after Ghostty has returned from key dispatch. Never reenter the
// core from its action callback or overtake a queued split or tab operation.
bool wb_pending_terminal_find(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSString *first=v.hostActions.firstObject;
    if(!first || (![first isEqual:@"start_search"] && ![first hasPrefix:@"start_search:"]))return false;
    NSWindow *w=v.window;
    return w.isKeyWindow && w.firstResponder==v && !w.attachedSheet && !NSApp.modalWindow &&
        !v.hasMarkedText && !v.leadSurrogate;
}
static void wbWakeTerminalFind(WBTerminal *v){
    if(!wb_pending_terminal_find((__bridge void *)v))return;
    void (^wake)(void)=objc_getAssociatedObject(v.window,&wbFindWake);
    if(wake)wake();
}
// Keep the action on its originating responder. GPUI owns the layout tree.
static bool wb_enqueue_host_action(ghostty_target_s target,ghostty_action_s event){
    if(target.tag!=GHOSTTY_TARGET_SURFACE||!target.target.surface)return false;
    NSString *binding=nil;
    switch(event.tag){
        // Keep terminal undo on the original surface even when a different
        // window becomes key before the host processes the queued action.
        case GHOSTTY_ACTION_UNDO:binding=@"undo";break;
        case GHOSTTY_ACTION_REDO:binding=@"redo";break;
        case GHOSTTY_ACTION_NEW_WINDOW:binding=@"new_window";break;
        case GHOSTTY_ACTION_NEW_TAB:binding=@"new_tab";break;
        case GHOSTTY_ACTION_MOVE_TAB_TO_NEW_WINDOW:binding=@"move_tab_to_new_window";break;
        case GHOSTTY_ACTION_MOVE_TAB:binding=[NSString stringWithFormat:@"move_tab:%zd",event.action.move_tab.amount];break;
        case GHOSTTY_ACTION_GOTO_WINDOW:
            binding=event.action.goto_window==GHOSTTY_GOTO_WINDOW_PREVIOUS?@"goto_window:previous":@"goto_window:next";break;
        case GHOSTTY_ACTION_GOTO_TAB:
            binding=[NSString stringWithFormat:@"goto_tab:%d",(int)event.action.goto_tab];break;
        case GHOSTTY_ACTION_TOGGLE_COMMAND_PALETTE:binding=@"toggle_command_palette";break;
        case GHOSTTY_ACTION_RESET_WINDOW_SIZE:binding=@"reset_window_size";break;
        case GHOSTTY_ACTION_TOGGLE_MAXIMIZE:binding=@"toggle_maximize";break;
        case GHOSTTY_ACTION_TOGGLE_FULLSCREEN:
            switch(event.action.toggle_fullscreen){
                case GHOSTTY_FULLSCREEN_NATIVE:binding=@"toggle_fullscreen:native";break;
                case GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE:binding=@"toggle_fullscreen:non-native";break;
                case GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE_VISIBLE_MENU:binding=@"toggle_fullscreen:visible-menu";break;
                case GHOSTTY_FULLSCREEN_MACOS_NON_NATIVE_PADDED_NOTCH:binding=@"toggle_fullscreen:padded-notch";break;
            }break;
        case GHOSTTY_ACTION_FLOAT_WINDOW:
            switch(event.action.float_window){
                case GHOSTTY_FLOAT_WINDOW_ON:binding=@"float_window:on";break;
                case GHOSTTY_FLOAT_WINDOW_OFF:binding=@"float_window:off";break;
                case GHOSTTY_FLOAT_WINDOW_TOGGLE:binding=@"toggle_window_float_on_top";break;
            }break;
        case GHOSTTY_ACTION_PROMPT_TITLE:
            if(event.action.prompt_title==GHOSTTY_PROMPT_TITLE_SURFACE)binding=@"prompt_surface_title";
            else if(event.action.prompt_title==GHOSTTY_PROMPT_TITLE_TAB)binding=@"prompt_tab_title";
            break;
        case GHOSTTY_ACTION_COPY_TITLE_TO_CLIPBOARD:binding=@"copy_title_to_clipboard";break;
        case GHOSTTY_ACTION_CLOSE_WINDOW:binding=@"close_window";break;
        case GHOSTTY_ACTION_CLOSE_TAB:
            switch(event.action.close_tab_mode){
                case GHOSTTY_ACTION_CLOSE_TAB_MODE_THIS:binding=@"close_tab:this";break;
                case GHOSTTY_ACTION_CLOSE_TAB_MODE_OTHER:binding=@"close_tab:other";break;
                case GHOSTTY_ACTION_CLOSE_TAB_MODE_RIGHT:binding=@"close_tab:right";break;
            }break;
        case GHOSTTY_ACTION_START_SEARCH:{
            // Ghostty always supplies a zero-terminated string, including
            // an empty one for start_search. The selection may change before
            // the GPUI action queue is drained, so copy the event payload now.
            const char *needle=event.action.start_search.needle;
            binding=needle && *needle ? [@"start_search:" stringByAppendingString:
                [NSString stringWithUTF8String:needle]?:@""] : @"start_search";
            break;
        }
        case GHOSTTY_ACTION_NEW_SPLIT:
            switch(event.action.new_split){
                case GHOSTTY_SPLIT_DIRECTION_UP:binding=@"new_split:up";break;
                case GHOSTTY_SPLIT_DIRECTION_DOWN:binding=@"new_split:down";break;
                case GHOSTTY_SPLIT_DIRECTION_LEFT:binding=@"new_split:left";break;
                case GHOSTTY_SPLIT_DIRECTION_RIGHT:binding=@"new_split:right";break;
            }break;
        case GHOSTTY_ACTION_GOTO_SPLIT:
            switch(event.action.goto_split){
                case GHOSTTY_GOTO_SPLIT_PREVIOUS:binding=@"goto_split:previous";break;
                case GHOSTTY_GOTO_SPLIT_NEXT:binding=@"goto_split:next";break;
                case GHOSTTY_GOTO_SPLIT_UP:binding=@"goto_split:up";break;
                case GHOSTTY_GOTO_SPLIT_DOWN:binding=@"goto_split:down";break;
                case GHOSTTY_GOTO_SPLIT_LEFT:binding=@"goto_split:left";break;
                case GHOSTTY_GOTO_SPLIT_RIGHT:binding=@"goto_split:right";break;
            }break;
        case GHOSTTY_ACTION_RESIZE_SPLIT:{
            NSString *direction=nil;
            switch(event.action.resize_split.direction){
                case GHOSTTY_RESIZE_SPLIT_UP:direction=@"up";break;
                case GHOSTTY_RESIZE_SPLIT_DOWN:direction=@"down";break;
                case GHOSTTY_RESIZE_SPLIT_LEFT:direction=@"left";break;
                case GHOSTTY_RESIZE_SPLIT_RIGHT:direction=@"right";break;
            }
            if(direction)binding=[NSString stringWithFormat:@"resize_split:%@,%u",direction,(unsigned)event.action.resize_split.amount];
            break;
        }
        case GHOSTTY_ACTION_TOGGLE_SPLIT_ZOOM:binding=@"toggle_split_zoom";break;
        case GHOSTTY_ACTION_EQUALIZE_SPLITS:binding=@"equalize_splits";break;
        default:return false;
    }
    WBTerminal *v=(__bridge WBTerminal *)ghostty_surface_userdata(target.target.surface);
    return wbQueueBinding(v,binding);
}
void wb_allow_host_actions(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    v.supportsHostActions=YES;
}
void wb_take_host_action(void *ptr,void *out,void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSString *binding=v.hostActions.firstObject;
    if(!binding)return;
    [v.hostActions removeObjectAtIndex:0];
    if(v.window.firstResponder==v)receive(out,(const uint8_t *)binding.UTF8String,[binding lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
}
