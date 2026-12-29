// TextKit layout needs no active window or user document.
#import <AppKit/AppKit.h>
#include "../native/ruler.inc"
#include "../native/caret.inc"

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSScrollView *scroll=[[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,720,480)];
        WBLineTextView *editor=[[WBLineTextView alloc] initWithFrame:scroll.bounds];
        editor.textColor=NSColor.textColor;
        scroll.documentView=editor;
        WBLineRuler *ruler=[[WBLineRuler alloc] initWithScrollView:scroll orientation:NSVerticalRuler];
        scroll.verticalRulerView=ruler;
        ruler.clientView=editor;
        NSString *row=@"中文e\u0301😀\r\n";
        editor.string=[@"" stringByPaddingToLength:row.length*999 withString:row startingAtIndex:0];
        [ruler rebuild];
        [editor.layoutManager ensureLayoutForTextContainer:editor.textContainer];
        [editor setSelectedRange:NSMakeRange(0,0)];
        if(!NSIsEmptyRect(editor.caretBand))return 7; // Read-only viewers never opt in.
        [editor enableCaretBand];
        if(editor.drawsBackground || editor.importsGraphics)return 8;
        if(ruler.offsets.length!=1000*sizeof(NSUInteger))return 2;
        for(NSString *name in @[@"Menlo",@"Monaco"]){
            for(NSNumber *size in @[@8,@13,@22,@13]){
                NSFont *base=[NSFont fontWithName:name size:size.doubleValue];
                if(!base)return 3;
                editor.font=base;
                ruler.documentFace=base;
                [ruler updateThickness];
                NSFont *face=ruler.style[NSFontAttributeName];
                if(![face.familyName isEqual:base.familyName] ||
                   face.pointSize!=MAX(8,base.pointSize-1))return 4;
                if(ruler.ruleThickness!=16+ceil([@"0000" sizeWithAttributes:ruler.style].width))return 5;
                [editor.layoutManager ensureLayoutForTextContainer:editor.textContainer];
                editor.selectedRange=NSMakeRange(0,0);
                NSRect initial=editor.caretBand;
                if(NSIsEmptyRect(initial) || NSWidth(initial)!=NSWidth(editor.bounds))return 9;
                editor.selectedRange=NSMakeRange(row.length,0);
                if(NSMinY(editor.caretBand)<=NSMinY(initial) ||
                   !NSEqualRects(editor.previousCaretBand,editor.caretBand))return 10;
                editor.selectedRange=NSMakeRange(0,2);
                if(!NSIsEmptyRect(editor.caretBand) || !NSIsEmptyRect(editor.previousCaretBand))return 11;
                for(NSUInteger i=0;i<=999;i++){
                    editor.selectedRange=NSMakeRange(i*row.length,0);
                    size_t position[2]={0,0};
                    wb_caret((__bridge void *)scroll,position);
                    if(position[0]!=i+1 || position[1]!=1)return 6;
                }
                if(!NSIsEmptyRect(editor.caretBand))return 12;
                fprintf(stderr,"caret movement=true selection_hidden=true eof_hidden=true font=%s size=%.0f ruler=%.0f rows=1000 ok\n",name.UTF8String,base.pointSize,face.pointSize);
            }
        }
        for(NSString *text in @[@"ab\n😀",@"abc😀",@"a\nb😀"]){
            editor.string=text;
            [ruler rebuild];
            editor.selectedRange=NSMakeRange(3,0);
            for(int i=0;i<3;i++){
                size_t position[2]={0,0};
                wb_caret((__bridge void *)scroll,position);
                if(position[0]!=([text containsString:@"\n"]?2:1)
                   ||position[1]!=([text hasPrefix:@"ab\n"]?1:([text hasPrefix:@"a\n"]?2:4)))return 13;
            }
        }
        fprintf(stderr,"caret same_offset=true rebuild=true repeated=true\n");
    }
    return 0;
}
