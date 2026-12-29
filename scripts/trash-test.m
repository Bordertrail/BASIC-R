// Standalone macOS test, run separately from ordinary UI checks. The argument
// list is intentionally empty. Never accept a caller-supplied file or enumerate Trash.
#import <Foundation/Foundation.h>
#include "../native/trash.inc"

int main(void){
    @autoreleasepool {
        NSFileManager *fm=NSFileManager.defaultManager;
        NSString *name=[@"BASIC-R-" stringByAppendingString:NSUUID.UUID.UUIDString];
        NSString *dir=[NSTemporaryDirectory() stringByAppendingPathComponent:name];
        NSError *error=nil;
        if(![fm createDirectoryAtPath:dir withIntermediateDirectories:NO
            attributes:@{NSFilePosixPermissions:@0700} error:&error])return 1;
        NSURL *file=[NSURL fileURLWithPath:[dir stringByAppendingPathComponent:[name stringByAppendingString:@" 临时测试.txt"]]];
        NSData *bytes=[name dataUsingEncoding:NSUTF8StringEncoding];
        if(![bytes writeToURL:file options:NSDataWritingWithoutOverwriting error:&error])return 2;
        const char *path=file.fileSystemRepresentation;
        struct stat st={0};
        if(lstat(path,&st) || !S_ISREG(st.st_mode) || st.st_uid!=getuid())return 3;
        if(wbTrashReviewed(path,st.st_dev,st.st_ino+1,nil,nil) || ![fm fileExistsAtPath:file.path])return 4;
        NSURL *result=nil;
        if(!wbTrashReviewed(path,st.st_dev,st.st_ino,&result,&error)){
            NSLog(@"Trash failed for %@ (%@)",name,error.localizedDescription);
            return 5;
        }
        BOOL absent=![fm fileExistsAtPath:file.path];
        if(!result || !absent || ![result.lastPathComponent isEqual:file.lastPathComponent] ||
           ![fm moveItemAtURL:result toURL:file error:&error]){
            NSLog(@"Could not restore isolated fixture %@ (%@)",name,error.localizedDescription);
            return 6;
        }
        if(![bytes isEqual:[NSData dataWithContentsOfURL:file]] ||
           unlink(file.fileSystemRepresentation)!=0 || rmdir(dir.fileSystemRepresentation)!=0)return 7;
        puts("Trash identity=true moved=true restored=true bytes=true cleaned=true");
    }
    return 0;
}
