// A standalone Services provider. Dashtext itself owns all storage and UI.
#import <Cocoa/Cocoa.h>
#import <fcntl.h>

@interface DashtextService : NSObject
@property(copy) NSURL *executable;
@end

@implementation DashtextService
- (NSString *)send:(NSPasteboard *)board review:(BOOL)review {
    NSString *text = [board stringForType:NSPasteboardTypeString];
    if (![text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length) return @"Select some plain text first.";
    NSData *input = [text dataUsingEncoding:NSUTF8StringEncoding];
    if (!input) return @"Could not encode the selection as UTF-8.";

    if (review && input.length > 1024 * 1024)
        return @"Quick Capture accepts up to 1 MiB.";
    if (memchr(input.bytes, 0, input.length)) return @"Select plain text without NUL bytes.";

    NSTask *task = [NSTask new];
    task.executableURL = self.executable;
    task.arguments = review ? @[@"capture", @"--stdin"] : @[@"new", @"--verbatim"];
    task.standardOutput = NSFileHandle.fileHandleWithNullDevice;
    task.standardError = NSFileHandle.fileHandleWithNullDevice;
    NSPipe *pipe = [NSPipe pipe];
    task.standardInput = pipe;
    NSFileHandle *writer = pipe.fileHandleForWriting;
    // An older or missing CLI may exit before reading any input.
    if (fcntl(writer.fileDescriptor, F_SETNOSIGPIPE, 1) == -1)
        return @"Could not prepare Dashtext input.";
    dispatch_semaphore_t exited = dispatch_semaphore_create(0);
    task.terminationHandler = ^(NSTask *child) {
        dispatch_semaphore_signal(exited);
    };
    if (![task launchAndReturnError:NULL])
        return @"Cannot launch Dashtext. Check the app location configured for Services.";

    // Bound the wait even if the reader stalls with a full pipe.
    dispatch_semaphore_t written = dispatch_semaphore_create(0);
    __block BOOL sent = NO;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        sent = [writer writeData:input error:NULL];
        [writer closeAndReturnError:NULL];
        dispatch_semaphore_signal(written);
    });
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC);
    if (dispatch_semaphore_wait(written, deadline))
        return @"Dashtext input timed out. Check Dashtext before retrying.";
    if (!sent) return @"Could not send the selection to Dashtext.";

    // A cold capture process hosts the GUI and may stay alive indefinitely.
    if (review) deadline = dispatch_time(DISPATCH_TIME_NOW, 300 * NSEC_PER_MSEC);
    if (dispatch_semaphore_wait(exited, deadline))
        return review ? nil : @"Save timed out. Check the Inbox before retrying.";
    if (task.terminationStatus == 0) return nil;
    return review ? @"Dashtext capture failed. Check support for capture --stdin."
                  : @"Dashtext could not save the selection.";
}

- (void)captureSelection:(NSPasteboard *)board userData:(NSString *)data error:(NSString **)error {
    NSString *failure = [self send:board review:YES];
    if (error) *error = failure;
}

- (void)saveSelection:(NSPasteboard *)board userData:(NSString *)data error:(NSString **)error {
    NSString *failure = [self send:board review:NO];
    if (error) *error = failure;
}
@end

#ifndef SERVICE_TEST
int main(void) {
    @autoreleasepool {
        NSBundle *bundle = NSBundle.mainBundle;
        __attribute__((objc_precise_lifetime)) DashtextService *provider = [DashtextService new];
        NSString *app = [bundle objectForInfoDictionaryKey:@"DashtextAppPath"];
        provider.executable = [NSURL fileURLWithPath:
            [app stringByAppendingPathComponent:@"Contents/MacOS/dashtext"]];
        NSRegisterServicesProvider(provider, bundle.bundleIdentifier);
        [NSRunLoop.currentRunLoop run];
    }
    return 0;
}
#endif
