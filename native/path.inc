// Mouse events and the consumer run on AppKit's main thread.
extern void wb_cwd(void *,void *,void (*)(void *,const uint8_t *,size_t));
extern bool wb_resolve_path(void *,const char *,const char *,const char *,size_t);
void wb_enable_paths(void *ptr,const char *root){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    v.projectRoot=[NSString stringWithUTF8String:root];
}
void wb_path_result(void *ptr,const char *name,size_t line,size_t column){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    v.pathResult=[NSString stringWithUTF8String:name];
    v.pathLine=line; v.pathColumn=column;
}
void wb_take_path(void *ptr, size_t *location,void *out,void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.pathResult)return;
    location[0]=v.pathLine;location[1]=v.pathColumn;
    receive(out,(const uint8_t *)v.pathResult.UTF8String,[v.pathResult lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
    v.pathResult=nil;
}
static void projectCwd(void *out,const uint8_t *data,size_t length){
    [(__bridge NSMutableData *)out appendBytes:data length:length];
}
static NSString *readCells(WBTerminal *v,int from,int to,int col,double *left,double *baseline){
    ghostty_selection_s rect={
        .top_left={GHOSTTY_POINT_VIEWPORT,GHOSTTY_POINT_COORD_EXACT,0,from},
        .bottom_right={GHOSTTY_POINT_VIEWPORT,GHOSTTY_POINT_COORD_EXACT,col,to}
    };
    ghostty_text_s data={0};
    if(!ghostty_surface_read_text(v.surface,rect,&data))return nil;
    if(left)*left=data.tl_px_x;
    if(baseline)*baseline=data.tl_px_y;
    NSString *value=[[NSString alloc] initWithBytes:data.text length:data.text_len encoding:NSUTF8StringEncoding];
    ghostty_surface_free_text(v.surface,&data);
    return value;
}
static bool projectClick(WBTerminal *v,NSEvent *event){
    NSUInteger mask=NSEventModifierFlagCommand|NSEventModifierFlagShift|NSEventModifierFlagOption|NSEventModifierFlagControl;
    if(!v.surface || !v.projectRoot || (event.modifierFlags&mask)!=NSEventModifierFlagCommand)return false;
    NSString *text=v.hoverLink;
    size_t end=0;
    if(!text.length){
        ghostty_surface_size_s size=ghostty_surface_size(v.surface);
        if(!size.rows||!size.columns||!size.cell_width_px||!size.cell_height_px)return false;
        double scale=v.window.backingScaleFactor?:1;
        double width=size.cell_width_px/scale,height=size.cell_height_px/scale;
        NSPoint point=[v convertPoint:event.locationInWindow fromView:nil];
        double left,baseline,x,y,w,h;
        if(!readCells(v,0,0,0,&left,&baseline))return false;
        ghostty_surface_ime_point(v.surface,&x,&y,&w,&h);
        double top=y-ceil((y-baseline)/height)*height;
        int row=floor((v.bounds.size.height-point.y-top)/height),col=floor((point.x-left)/width);
        if(row<0||row>=size.rows||col<0||col>=size.columns)return false;
        int first=MAX(0,row-3);
        NSString *prefix=readCells(v,first,row,col,NULL,NULL);
        text=readCells(v,first,MIN(size.rows-1,row+3),size.columns-1,NULL,NULL);
        end=[prefix lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
        if(!end||end>[text lengthOfBytesUsingEncoding:NSUTF8StringEncoding]||memcmp(prefix.UTF8String,text.UTF8String,end))return false;
    }
    NSMutableData *cwd=[NSMutableData data];
    wb_cwd((__bridge void *)v,(__bridge void *)cwd,projectCwd);
    [cwd appendBytes:"" length:1];
    return wb_resolve_path((__bridge void *)v,v.projectRoot.UTF8String,cwd.bytes,text.UTF8String,end);
}
