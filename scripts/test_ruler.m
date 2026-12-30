// TextKit layout needs no active window or user document.
#import <AppKit/AppKit.h>
#include "../native/ruler.inc"
#include "../native/caret.inc"
#include "../native/source_utf8.inc"

static int checkEncoding(void) {
    for(NSString *text in @[@"", @"中文\r\ne\u0301😀", @"é", @"a\0b",
            [[@"" stringByPaddingToLength:8191 withString:@"a" startingAtIndex:0] stringByAppendingString:@"😀中文"],
            [@"" stringByPaddingToLength:131072 withString:@"汉" startingAtIndex:0],
            [@"" stringByPaddingToLength:2*1024*1024 withString:@"abc" startingAtIndex:0]]) {
        NSData *bytes=[text dataUsingEncoding:NSUTF8StringEncoding];
        NSMutableData *copy=[NSMutableData dataWithLength:bytes.length];
        if(wbCopyBoundedUTF8(text,copy.mutableBytes,copy.length)!=bytes.length || ![bytes isEqual:copy])return 16;
        if(!wbSourceMatchesText(text,bytes.bytes,bytes.length,text.length))return 17;
        if(bytes.length) {
            if(wbCopyBoundedUTF8(text,copy.mutableBytes,copy.length-1)!=SIZE_MAX)return 18;
            ((uint8_t *)copy.mutableBytes)[copy.length-1]^=1;
            if(wbSourceMatchesText(text,copy.bytes,copy.length,text.length))return 19;
        }
        if(bytes.length>256*1024 && wbCopyBoundedUTF8(text,copy.mutableBytes,256*1024)!=SIZE_MAX)return 20;
    }
    NSData *combined=[@"é" dataUsingEncoding:NSUTF8StringEncoding];
    if(wbSourceMatchesText(@"e\u0301",combined.bytes,combined.length,1))return 21;
    fprintf(stderr,"source exact=true bounded=true utf16=true long=true\n");
    return 0;
}

int main(void) {
    @autoreleasepool {
        int result=checkEncoding();
        if(result)return result;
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
        [ruler observeStorage:editor.textStorage];
        NSArray *edits=@[@"",@"\n",@"\r",@"新\r\n",@"\302\205",@"\u2028",@"\u2029",@"😀",@"e\u0301"];
        NSUInteger checks=0;
        for(NSString *body in @[@"a\r\nb\rc\nd\302\205e\u2028f\u2029g\r\n",@"\r\n\r\n\n\n",@"\n",@"中文",@""]) {
            for(NSUInteger i=0;i<=body.length;i++)for(NSUInteger j=i;j<=body.length;j++){
                for(NSString *replacement in edits) @autoreleasepool {
                    ruler.loading=YES;
                    editor.string=body;
                    ruler.loading=NO;
                    [ruler rebuild];
                    [editor.textStorage replaceCharactersInRange:NSMakeRange(i,j-i) withString:replacement];
                    if(ruler.indexedLength!=editor.string.length)return 14;
                    [ruler finishEdit];
                    NSData *incremental=[ruler.offsets copy];
                    [ruler rebuild];
                    if(![incremental isEqual:ruler.offsets]){
                        fprintf(stderr,"mismatch i=%zu j=%zu n=%zu\n",(size_t)i,(size_t)j,(size_t)body.length);
                        return 15;
                    }
                    checks++;
                }
            }
        }
        fprintf(stderr,"incremental line index edits=%zu identical=true\n",(size_t)checks);
    }
    return 0;
}
