#include <stddef.h>
#include <stdint.h>

#if defined(_WIN32)
#define RCPL_EXPORT __declspec(dllexport)
#else
#define RCPL_EXPORT __attribute__((visibility("default")))
#endif

#define RCPL_DESCRIPTOR_MAGIC UINT64_C(0x5243504C504C5547)

typedef int32_t RcplStatus;
typedef void *PluginHandlePtr;

typedef struct {
    uint32_t major;
    uint32_t minor;
    uint32_t patch;
} AbiVersion;

typedef struct {
    const uint8_t *ptr;
    size_t len;
} RcplStr;

typedef struct {
    const RcplStr *ptr;
    size_t len;
} RcplStrList;

typedef struct {
    RcplStr id;
    RcplStr version_requirement;
    uint32_t flags;
    uint32_t reserved;
} PluginDependency;

typedef struct {
    const PluginDependency *ptr;
    size_t len;
} PluginDependencyList;

typedef struct {
    RcplStatus code;
    uint32_t message_len;
    uint8_t message[256];
} RcplError;

typedef RcplStatus (*PluginCreateFn)(
    const void *host,
    PluginHandlePtr *out_handle,
    RcplError *error
);
typedef RcplStatus (*PluginStartFn)(PluginHandlePtr handle, RcplError *error);
typedef RcplStatus (*PluginStopFn)(PluginHandlePtr handle, RcplError *error);
typedef void (*PluginDestroyFn)(PluginHandlePtr handle);

typedef struct {
    uint64_t magic;
    size_t struct_size;
    AbiVersion abi_version;
    RcplStr id;
    RcplStr name;
    RcplStr version;
    RcplStr description;
    RcplStrList authors;
    RcplStr license;
    RcplStr homepage;
    PluginDependencyList dependencies;
    RcplStrList capabilities;
    PluginCreateFn create;
    PluginStartFn start;
    PluginStopFn stop;
    PluginDestroyFn destroy;
    size_t reserved[4];
} PluginDescriptor;

#define RCPL_STR(literal) \
    { (const uint8_t *)(literal), sizeof(literal) - 1 }
#define RCPL_EMPTY_STR { NULL, 0 }
#define RCPL_EMPTY_STR_LIST { NULL, 0 }
#define RCPL_EMPTY_DEPENDENCIES { NULL, 0 }

static const char PLUGIN_ID[] = "com.example.c-abi";
static const char PLUGIN_NAME[] = "C ABI test plugin";
static const char PLUGIN_VERSION[] = "1.0.0";
static const char PLUGIN_DESCRIPTION[] = "Implements the RCPL ABI directly in C.";
static const char PLUGIN_LICENSE[] = "MIT";
static int plugin_state;

static RcplStatus c_create(
    const void *host,
    PluginHandlePtr *out_handle,
    RcplError *error
) {
    (void)host;
    if (out_handle == NULL || error == NULL) {
        return -1;
    }
    *out_handle = &plugin_state;
    return 0;
}

static RcplStatus c_start(PluginHandlePtr handle, RcplError *error) {
    return handle == &plugin_state && error != NULL ? 0 : -1;
}

static RcplStatus c_stop(PluginHandlePtr handle, RcplError *error) {
    return handle == &plugin_state && error != NULL ? 0 : -1;
}

static void c_destroy(PluginHandlePtr handle) {
    (void)handle;
}

static const PluginDescriptor DESCRIPTOR = {
    RCPL_DESCRIPTOR_MAGIC,
    sizeof(PluginDescriptor),
    { 1, 0, 0 },
    RCPL_STR(PLUGIN_ID),
    RCPL_STR(PLUGIN_NAME),
    RCPL_STR(PLUGIN_VERSION),
    RCPL_STR(PLUGIN_DESCRIPTION),
    RCPL_EMPTY_STR_LIST,
    RCPL_STR(PLUGIN_LICENSE),
    RCPL_EMPTY_STR,
    RCPL_EMPTY_DEPENDENCIES,
    RCPL_EMPTY_STR_LIST,
    c_create,
    c_start,
    c_stop,
    c_destroy,
    { 0, 0, 0, 0 }
};

RCPL_EXPORT const PluginDescriptor *rcpl_plugin_descriptor_v1(void) {
    return &DESCRIPTOR;
}
