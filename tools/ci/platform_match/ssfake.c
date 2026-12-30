/* A test layer for Vulkan: gives the driver below it another face. It is switched by the variable SSFAKE, a list of words:
   card      the device says it is a graphics card of its own (a software driver is never chosen before Windows' own)
   old10     the device knows Vulkan 1.0 only and none of the later extensions the renderer asks for
   old11     the device knows Vulkan 1.1 only
   nodevice  making the device fails, as with a broken driver
   hang      making the device never ends
   crash     making the device reads a forbidden address, as with a broken driver
   Without the variable nothing is changed. */
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#ifdef _WIN32
#include <windows.h>
#define NAP() Sleep(1000)
#else
#include <unistd.h>
#define NAP() sleep(1)
#endif
#include <vulkan/vulkan.h>
#include <vulkan/vk_layer.h>
#ifdef _WIN32
#define OUT __declspec(dllexport)
#else
#define OUT __attribute__((visibility("default")))
#endif
static PFN_vkGetInstanceProcAddr next_gipa; static PFN_vkGetDeviceProcAddr next_gdpa; static VkInstance the_instance;
static int has(const char *w) { const char *e = getenv("SSFAKE"); return e && strstr(e, w) != NULL; }
#define NEXT(name) ((PFN_##name)next_gipa(the_instance, #name))
static void face(VkPhysicalDeviceProperties *p) {
    if (has("card")) p->deviceType = VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU;
    if (has("old10")) p->apiVersion = VK_MAKE_API_VERSION(0, 1, 0, 3);
    if (has("old11")) p->apiVersion = VK_MAKE_API_VERSION(0, 1, 1, 70);
}
static VKAPI_ATTR void VKAPI_CALL Properties(VkPhysicalDevice d, VkPhysicalDeviceProperties *p) { NEXT(vkGetPhysicalDeviceProperties)(d, p); face(p); }
static VKAPI_ATTR void VKAPI_CALL Properties2(VkPhysicalDevice d, VkPhysicalDeviceProperties2 *p) {
    PFN_vkGetPhysicalDeviceProperties2 f = NEXT(vkGetPhysicalDeviceProperties2); if (!f) f = (PFN_vkGetPhysicalDeviceProperties2)next_gipa(the_instance, "vkGetPhysicalDeviceProperties2KHR");
    f(d, p); face(&p->properties);
}
static VKAPI_ATTR VkResult VKAPI_CALL Extensions(VkPhysicalDevice d, const char *layer, uint32_t *n, VkExtensionProperties *out) {
    if (!has("old10") || layer) return NEXT(vkEnumerateDeviceExtensionProperties)(d, layer, n, out);
    static VkExtensionProperties all[512], kept[512]; uint32_t c = 512, k = 0; VkResult r = NEXT(vkEnumerateDeviceExtensionProperties)(d, NULL, &c, all); if (r < 0) return r;
    for (uint32_t i = 0; i < c; i++) if (!strcmp(all[i].extensionName, "VK_KHR_swapchain") || !strcmp(all[i].extensionName, "VK_KHR_sampler_mirror_clamp_to_edge")) kept[k++] = all[i];
    if (!out) { *n = k; return VK_SUCCESS; }
    uint32_t m = *n < k ? *n : k; memcpy(out, kept, m * sizeof *out); *n = m; return m < k ? VK_INCOMPLETE : VK_SUCCESS;
}
static VKAPI_ATTR VkResult VKAPI_CALL Instance(const VkInstanceCreateInfo *ci, const VkAllocationCallbacks *a, VkInstance *out) {
    VkLayerInstanceCreateInfo *l = (VkLayerInstanceCreateInfo *)ci->pNext;
    while (l && !(l->sType == VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO && l->function == VK_LAYER_LINK_INFO)) l = (VkLayerInstanceCreateInfo *)l->pNext;
    if (!l) return VK_ERROR_INITIALIZATION_FAILED;
    PFN_vkGetInstanceProcAddr g = l->u.pLayerInfo->pfnNextGetInstanceProcAddr; l->u.pLayerInfo = l->u.pLayerInfo->pNext;
    VkResult r = ((PFN_vkCreateInstance)g(NULL, "vkCreateInstance"))(ci, a, out);
    if (r == VK_SUCCESS) { next_gipa = g; the_instance = *out; if (getenv("SSFAKE")) { fprintf(stderr, "ssfake: the Vulkan driver is changed by SSFAKE=%s\n", getenv("SSFAKE")); fflush(stderr); } }
    return r;
}
static VKAPI_ATTR VkResult VKAPI_CALL Device(VkPhysicalDevice d, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *out) {
    VkLayerDeviceCreateInfo *l = (VkLayerDeviceCreateInfo *)ci->pNext;
    while (l && !(l->sType == VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO && l->function == VK_LAYER_LINK_INFO)) l = (VkLayerDeviceCreateInfo *)l->pNext;
    if (has("nodevice") || !l) return VK_ERROR_INITIALIZATION_FAILED;
    while (has("hang")) NAP();
    if (has("crash")) *(volatile int *)8 = 1;
    PFN_vkGetInstanceProcAddr g = l->u.pLayerInfo->pfnNextGetInstanceProcAddr; next_gdpa = l->u.pLayerInfo->pfnNextGetDeviceProcAddr; l->u.pLayerInfo = l->u.pLayerInfo->pNext;
    return ((PFN_vkCreateDevice)g(the_instance, "vkCreateDevice"))(d, ci, a, out);
}
static VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL DeviceProc(VkDevice d, const char *n) { return !strcmp(n, "vkGetDeviceProcAddr") ? (PFN_vkVoidFunction)DeviceProc : next_gdpa(d, n); }
static VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL InstanceProc(VkInstance i, const char *n) {
    static const struct { const char *n; PFN_vkVoidFunction f; } T[] = {
        {"vkGetInstanceProcAddr", (PFN_vkVoidFunction)InstanceProc}, {"vkGetDeviceProcAddr", (PFN_vkVoidFunction)DeviceProc}, {"vkCreateInstance", (PFN_vkVoidFunction)Instance}, {"vkCreateDevice", (PFN_vkVoidFunction)Device},
        {"vkGetPhysicalDeviceProperties", (PFN_vkVoidFunction)Properties}, {"vkGetPhysicalDeviceProperties2", (PFN_vkVoidFunction)Properties2}, {"vkGetPhysicalDeviceProperties2KHR", (PFN_vkVoidFunction)Properties2},
        {"vkEnumerateDeviceExtensionProperties", (PFN_vkVoidFunction)Extensions}};
    for (size_t k = 0; k < sizeof T / sizeof *T; k++) if (!strcmp(n, T[k].n)) return T[k].f;
    return next_gipa ? next_gipa(i, n) : NULL;
}
OUT VKAPI_ATTR VkResult VKAPI_CALL vkNegotiateLoaderLayerInterfaceVersion(VkNegotiateLayerInterface *v) {
    if (v->loaderLayerInterfaceVersion < 2) return VK_ERROR_INITIALIZATION_FAILED;
    v->loaderLayerInterfaceVersion = 2; v->pfnGetInstanceProcAddr = InstanceProc; v->pfnGetDeviceProcAddr = DeviceProc; v->pfnGetPhysicalDeviceProcAddr = NULL; return VK_SUCCESS;
}
