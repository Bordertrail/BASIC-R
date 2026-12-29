#include <sys/stat.h>
static bool wbTrashReviewed(const char *path,uint64_t device,uint64_t inode,NSURL **result,NSError **error){
    if(!path || !*path)return false;
    NSString *name=[NSString stringWithUTF8String:path];
    if(!name.length || !name.isAbsolutePath)return false;
    NSURL *url=[NSURL fileURLWithPath:name];
    struct stat st={0};
    if(lstat(path,&st) || (!S_ISREG(st.st_mode)&&!S_ISDIR(st.st_mode)) ||
        (uint64_t)st.st_dev!=device || (uint64_t)st.st_ino!=inode)return false;
#ifdef WB_FIXTURES
    if(testing){
        // Never move any item from the normal scripted UI checks into the
        // user's Trash, even if a regression bypasses a confirmation.
        fprintf(stderr,"Unexpected fixture trash request\n");
        return false;
    }
#endif
    return [NSFileManager.defaultManager trashItemAtURL:url resultingItemURL:result error:error];
}
