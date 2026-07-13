#include <napi.h>

#include <mpv/client.h>
#include <mpv/render.h>

#include <atomic>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#ifdef _WIN32
#include <windows.h>
#endif

namespace {

struct MpvApi {
#ifdef _WIN32
    HMODULE library = nullptr;
#endif
    mpv_handle *(*create)() = nullptr;
    int (*initialize)(mpv_handle *) = nullptr;
    void (*terminateDestroy)(mpv_handle *) = nullptr;
    int (*setOptionString)(mpv_handle *, const char *, const char *) = nullptr;
    int (*command)(mpv_handle *, const char *[]) = nullptr;
    int (*setProperty)(mpv_handle *, const char *, mpv_format, void *) = nullptr;
    int (*getProperty)(mpv_handle *, const char *, mpv_format, void *) = nullptr;
    char *(*getPropertyString)(mpv_handle *, const char *) = nullptr;
    void (*freeData)(void *) = nullptr;
    int (*observeProperty)(mpv_handle *, uint64_t, const char *, mpv_format) = nullptr;
    mpv_event *(*waitEvent)(mpv_handle *, double) = nullptr;
    const char *(*errorString)(int) = nullptr;
    const char *(*eventName)(mpv_event_id) = nullptr;
    int (*renderContextCreate)(mpv_render_context **, mpv_handle *, mpv_render_param *) = nullptr;
    void (*renderContextSetUpdateCallback)(mpv_render_context *, mpv_render_update_fn, void *) = nullptr;
    uint64_t (*renderContextUpdate)(mpv_render_context *) = nullptr;
    int (*renderContextRender)(mpv_render_context *, mpv_render_param *) = nullptr;
    void (*renderContextFree)(mpv_render_context *) = nullptr;
};

std::string wideToUtf8(const std::wstring &value)
{
    if (value.empty())
        return {};
    const int size = WideCharToMultiByte(CP_UTF8, 0, value.c_str(), -1, nullptr, 0, nullptr, nullptr);
    std::string out(size > 0 ? size - 1 : 0, '\0');
    if (size > 0)
        WideCharToMultiByte(CP_UTF8, 0, value.c_str(), -1, out.data(), size, nullptr, nullptr);
    return out;
}

std::wstring utf8ToWide(const std::string &value)
{
    if (value.empty())
        return {};
    const int size = MultiByteToWideChar(CP_UTF8, 0, value.c_str(), -1, nullptr, 0);
    std::wstring out(size > 0 ? size - 1 : 0, L'\0');
    if (size > 0)
        MultiByteToWideChar(CP_UTF8, 0, value.c_str(), -1, out.data(), size);
    return out;
}

template <typename T>
bool loadSymbol(MpvApi *api, T *target, const char *name)
{
#ifdef _WIN32
    *target = reinterpret_cast<T>(GetProcAddress(api->library, name));
#else
    *target = nullptr;
#endif
    return *target != nullptr;
}

std::string mpvError(const MpvApi &api, int status)
{
    if (api.errorString)
        return api.errorString(status);
    return "mpv error " + std::to_string(status);
}

struct PlayerEvent {
    std::string type;
    double number = 0.0;
    bool flag = false;
    std::string message;
};

class NativeMpvController final : public Napi::ObjectWrap<NativeMpvController> {
public:
    static Napi::Object Init(Napi::Env env, Napi::Object exports)
    {
        Napi::Function ctor = DefineClass(env, "NativeMpvController", {
            InstanceMethod("available", &NativeMpvController::Available),
            InstanceMethod("position", &NativeMpvController::Position),
            InstanceMethod("duration", &NativeMpvController::Duration),
            InstanceMethod("paused", &NativeMpvController::Paused),
            InstanceMethod("volume", &NativeMpvController::Volume),
            InstanceMethod("load", &NativeMpvController::Load),
            InstanceMethod("stop", &NativeMpvController::Stop),
            InstanceMethod("setPaused", &NativeMpvController::SetPaused),
            InstanceMethod("seek", &NativeMpvController::Seek),
            InstanceMethod("setVolume", &NativeMpvController::SetVolume),
            InstanceMethod("setSpeed", &NativeMpvController::SetSpeed),
            InstanceMethod("loadSubtitle", &NativeMpvController::LoadSubtitle),
            InstanceMethod("setSubtitleVisibility", &NativeMpvController::SetSubtitleVisibility),
            InstanceMethod("setSubtitlePosition", &NativeMpvController::SetSubtitlePosition),
            InstanceMethod("setSubtitleScale", &NativeMpvController::SetSubtitleScale),
            InstanceMethod("audioTracks", &NativeMpvController::AudioTracks),
            InstanceMethod("setAudioTrack", &NativeMpvController::SetAudioTrack),
            InstanceMethod("setAudioDelay", &NativeMpvController::SetAudioDelay),
            InstanceMethod("setHardwareAcceleration", &NativeMpvController::SetHardwareAcceleration),
            InstanceMethod("createSoftwareRenderer", &NativeMpvController::CreateSoftwareRenderer),
            InstanceMethod("renderFrame", &NativeMpvController::RenderFrame),
            InstanceMethod("destroyRenderer", &NativeMpvController::DestroyRenderer),
            InstanceMethod("dispose", &NativeMpvController::Dispose),
        });
        exports.Set("NativeMpvController", ctor);
        return exports;
    }

    explicit NativeMpvController(const Napi::CallbackInfo &info)
        : Napi::ObjectWrap<NativeMpvController>(info)
    {
        Napi::Env env = info.Env();
        if (info.Length() < 1 || !info[0].IsString())
            throw Napi::TypeError::New(env, "mpv dll path is required");
        const std::string dllPath = info[0].As<Napi::String>().Utf8Value();
        if (info.Length() >= 2 && info[1].IsFunction()) {
            eventCallback_ = Napi::ThreadSafeFunction::New(
                env,
                info[1].As<Napi::Function>(),
                "mpv-events",
                0,
                1);
        }
        initialize(dllPath);
    }

    ~NativeMpvController() override
    {
        dispose();
    }

private:
    void initialize(const std::string &dllPath)
    {
#ifdef _WIN32
        api_.library = LoadLibraryW(utf8ToWide(dllPath).c_str());
        if (!api_.library)
            throw Napi::Error::New(Env(), "could not load libmpv: " + wideToUtf8(lastWindowsError()));
#else
        throw Napi::Error::New(Env(), "mpv addon currently supports Windows only");
#endif
        if (!loadSymbol(&api_, &api_.create, "mpv_create") ||
            !loadSymbol(&api_, &api_.initialize, "mpv_initialize") ||
            !loadSymbol(&api_, &api_.terminateDestroy, "mpv_terminate_destroy") ||
            !loadSymbol(&api_, &api_.setOptionString, "mpv_set_option_string") ||
            !loadSymbol(&api_, &api_.command, "mpv_command") ||
            !loadSymbol(&api_, &api_.setProperty, "mpv_set_property") ||
            !loadSymbol(&api_, &api_.getProperty, "mpv_get_property") ||
            !loadSymbol(&api_, &api_.getPropertyString, "mpv_get_property_string") ||
            !loadSymbol(&api_, &api_.freeData, "mpv_free") ||
            !loadSymbol(&api_, &api_.observeProperty, "mpv_observe_property") ||
            !loadSymbol(&api_, &api_.waitEvent, "mpv_wait_event") ||
            !loadSymbol(&api_, &api_.errorString, "mpv_error_string") ||
            !loadSymbol(&api_, &api_.eventName, "mpv_event_name") ||
            !loadSymbol(&api_, &api_.renderContextCreate, "mpv_render_context_create") ||
            !loadSymbol(&api_, &api_.renderContextSetUpdateCallback, "mpv_render_context_set_update_callback") ||
            !loadSymbol(&api_, &api_.renderContextUpdate, "mpv_render_context_update") ||
            !loadSymbol(&api_, &api_.renderContextRender, "mpv_render_context_render") ||
            !loadSymbol(&api_, &api_.renderContextFree, "mpv_render_context_free")) {
            throw Napi::Error::New(Env(), "libmpv is missing required symbols");
        }

        handle_ = api_.create();
        if (!handle_)
            throw Napi::Error::New(Env(), "mpv_create failed");
        // Command-only callers can use mpv without a render consumer. The
        // software renderer switches this to libmpv before media is loaded.
        setOption("vo", "null");
        setOption("hwdec", "auto-safe");
        setOption("idle", "yes");
        setOption("terminal", "no");
        setOption("input-default-bindings", "no");

        check(api_.initialize(handle_), "initialize mpv");
        api_.observeProperty(handle_, 0, "time-pos", MPV_FORMAT_DOUBLE);
        api_.observeProperty(handle_, 0, "duration", MPV_FORMAT_DOUBLE);
        api_.observeProperty(handle_, 0, "pause", MPV_FORMAT_FLAG);
        available_ = true;
        running_ = true;
        eventThread_ = std::thread([this] { eventLoop(); });
        emitAvailable();
    }

    static void onRenderUpdate(void *ctx)
    {
        auto *self = static_cast<NativeMpvController *>(ctx);
        if (self)
            self->emitSimple("frame-ready");
    }

#ifdef _WIN32
    std::wstring lastWindowsError() const
    {
        wchar_t *buffer = nullptr;
        const DWORD code = GetLastError();
        FormatMessageW(
            FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
            nullptr,
            code,
            MAKELANGID(LANG_NEUTRAL, SUBLANG_DEFAULT),
            reinterpret_cast<LPWSTR>(&buffer),
            0,
            nullptr);
        std::wstring message = buffer ? buffer : L"unknown Windows error";
        if (buffer)
            LocalFree(buffer);
        return message;
    }
#endif

    void setOption(const char *name, const char *value)
    {
        check(api_.setOptionString(handle_, name, value), std::string("set mpv option ") + name);
    }

    void check(int status, const std::string &operation)
    {
        if (status >= 0)
            return;
        throw Napi::Error::New(Env(), operation + " failed: " + mpvError(api_, status));
    }

    void eventLoop()
    {
        while (running_) {
            mpv_event *event = api_.waitEvent(handle_, 0.1);
            if (!event || event->event_id == MPV_EVENT_NONE)
                continue;
            if (event->error < 0)
                emitError(std::string(api_.eventName(event->event_id)) + " failed: " + mpvError(api_, event->error));

            switch (event->event_id) {
            case MPV_EVENT_PROPERTY_CHANGE:
                handlePropertyChange(static_cast<mpv_event_property *>(event->data));
                break;
            case MPV_EVENT_FILE_LOADED:
                emitSimple("tracks-changed");
                break;
            case MPV_EVENT_END_FILE:
                handleEndFile(static_cast<mpv_event_end_file *>(event->data));
                break;
            case MPV_EVENT_SHUTDOWN:
                return;
            default:
                break;
            }
        }
    }

    void handlePropertyChange(mpv_event_property *property)
    {
        if (!property || !property->name || !property->data)
            return;
        const std::string name(property->name);
        if (name == "time-pos" && property->format == MPV_FORMAT_DOUBLE) {
            const double value = *static_cast<double *>(property->data);
            {
                std::lock_guard<std::mutex> lock(stateMutex_);
                position_ = value;
            }
            emitNumber("position", value);
        } else if (name == "duration" && property->format == MPV_FORMAT_DOUBLE) {
            const double value = *static_cast<double *>(property->data);
            {
                std::lock_guard<std::mutex> lock(stateMutex_);
                duration_ = value;
            }
            emitNumber("duration", value);
        } else if (name == "pause" && property->format == MPV_FORMAT_FLAG) {
            const bool value = *static_cast<int *>(property->data) != 0;
            {
                std::lock_guard<std::mutex> lock(stateMutex_);
                paused_ = value;
            }
            emitFlag("paused", value);
        }
    }

    void handleEndFile(mpv_event_end_file *endFile)
    {
        if (!endFile)
            return;
        if (endFile->reason == MPV_END_FILE_REASON_EOF) {
            emitSimple("eof");
        } else if (endFile->reason == MPV_END_FILE_REASON_ERROR) {
            emitError("Playback failed: " + mpvError(api_, endFile->error));
        }
    }

    void emitAvailable()
    {
        emitFlag("available", available_);
    }

    void emitSimple(const std::string &type)
    {
        emitEvent(new PlayerEvent{ type });
    }

    void emitNumber(const std::string &type, double value)
    {
        auto *event = new PlayerEvent;
        event->type = type;
        event->number = value;
        emitEvent(event);
    }

    void emitFlag(const std::string &type, bool value)
    {
        auto *event = new PlayerEvent;
        event->type = type;
        event->flag = value;
        emitEvent(event);
    }

    void emitError(const std::string &message)
    {
        auto *event = new PlayerEvent;
        event->type = "error";
        event->message = message;
        emitEvent(event);
    }

    void emitEvent(PlayerEvent *event)
    {
        if (!eventCallback_) {
            delete event;
            return;
        }
        napi_status status = eventCallback_.NonBlockingCall(event, [](Napi::Env env, Napi::Function js, PlayerEvent *event) {
            Napi::Object out = Napi::Object::New(env);
            out.Set("type", event->type);
            if (event->type == "position" || event->type == "duration" || event->type == "volume" || event->type == "speed")
                out.Set("value", event->number);
            else if (event->type == "paused" || event->type == "available")
                out.Set("value", event->flag);
            else if (event->type == "error")
                out.Set("message", event->message);
            js.Call({ out });
            delete event;
        });
        if (status != napi_ok)
            delete event;
    }

    Napi::Value Available(const Napi::CallbackInfo &info)
    {
        return Napi::Boolean::New(info.Env(), available_);
    }

    Napi::Value Position(const Napi::CallbackInfo &info)
    {
        std::lock_guard<std::mutex> lock(stateMutex_);
        return Napi::Number::New(info.Env(), position_);
    }

    Napi::Value Duration(const Napi::CallbackInfo &info)
    {
        std::lock_guard<std::mutex> lock(stateMutex_);
        return Napi::Number::New(info.Env(), duration_);
    }

    Napi::Value Paused(const Napi::CallbackInfo &info)
    {
        std::lock_guard<std::mutex> lock(stateMutex_);
        return Napi::Boolean::New(info.Env(), paused_);
    }

    Napi::Value Volume(const Napi::CallbackInfo &info)
    {
        return Napi::Number::New(info.Env(), volume_);
    }

    Napi::Value Load(const Napi::CallbackInfo &info)
    {
        if (info.Length() < 1 || !info[0].IsString())
            throw Napi::TypeError::New(info.Env(), "url is required");
        const std::string url = info[0].As<Napi::String>().Utf8Value();
        if (url.empty()) {
            emitError("Cannot load an empty media URL");
            return info.Env().Undefined();
        }
        const char *args[] = { "loadfile", url.c_str(), "replace", nullptr };
        check(api_.command(handle_, args), "load media");
        return info.Env().Undefined();
    }

    Napi::Value Stop(const Napi::CallbackInfo &info)
    {
        const char *args[] = { "stop", nullptr };
        check(api_.command(handle_, args), "stop media");
        {
            std::lock_guard<std::mutex> lock(stateMutex_);
            position_ = 0.0;
        }
        emitNumber("position", 0.0);
        return info.Env().Undefined();
    }

    Napi::Value SetPaused(const Napi::CallbackInfo &info)
    {
        const bool paused = info.Length() > 0 && info[0].ToBoolean();
        int flag = paused ? 1 : 0;
        check(api_.setProperty(handle_, "pause", MPV_FORMAT_FLAG, &flag), "set pause");
        {
            std::lock_guard<std::mutex> lock(stateMutex_);
            paused_ = paused;
        }
        emitFlag("paused", paused);
        return info.Env().Undefined();
    }

    Napi::Value Seek(const Napi::CallbackInfo &info)
    {
        double seconds = info.Length() > 0 ? info[0].ToNumber().DoubleValue() : 0.0;
        if (seconds < 0.0)
            seconds = 0.0;
        // time-pos is MPV_ERROR_PROPERTY_UNAVAILABLE when no media is loaded yet
        // (idle / still buffering). mpv_set_property returns a negative status but
        // the seek simply has no effect — mirror the C++ client, which calls
        // checkStatus() (logs/emit only) and never aborts. Throwing here surfaced
        // as "seek failed: Property unavailable" in the UI and broke the seek bar.
        const int status = api_.setProperty(handle_, "time-pos", MPV_FORMAT_DOUBLE, &seconds);
        if (status < 0) {
            emitError("seek (time-pos) unavailable: " + mpvError(api_, status));
        } else {
            std::lock_guard<std::mutex> lock(stateMutex_);
            position_ = seconds;
            emitNumber("position", seconds);
        }
        return info.Env().Undefined();
    }

    Napi::Value SetVolume(const Napi::CallbackInfo &info)
    {
        int volume = info.Length() > 0 ? info[0].ToNumber().Int32Value() : 100;
        if (volume < 0)
            volume = 0;
        if (volume > 100)
            volume = 100;
        double mpvVolume = static_cast<double>(volume);
        check(api_.setProperty(handle_, "volume", MPV_FORMAT_DOUBLE, &mpvVolume), "set volume");
        volume_ = volume;
        emitNumber("volume", volume);
        return info.Env().Undefined();
    }

    Napi::Value SetSpeed(const Napi::CallbackInfo &info)
    {
        double speed = info.Length() > 0 ? info[0].ToNumber().DoubleValue() : 1.0;
        if (speed < 0.25)
            speed = 0.25;
        if (speed > 4.0)
            speed = 4.0;
        check(api_.setProperty(handle_, "speed", MPV_FORMAT_DOUBLE, &speed), "set speed");
        speed_ = speed;
        emitNumber("speed", speed);
        return info.Env().Undefined();
    }

    Napi::Value LoadSubtitle(const Napi::CallbackInfo &info)
    {
        if (info.Length() < 1 || !info[0].IsString())
            throw Napi::TypeError::New(info.Env(), "subtitle path is required");
        const std::string filePath = info[0].As<Napi::String>().Utf8Value();
        if (filePath.empty())
            throw Napi::TypeError::New(info.Env(), "subtitle path is required");
        const char *args[] = { "sub-add", filePath.c_str(), "select", nullptr };
        check(api_.command(handle_, args), "load subtitle");
        return info.Env().Undefined();
    }

    Napi::Value SetSubtitleVisibility(const Napi::CallbackInfo &info)
    {
        int visible = info.Length() > 0 && info[0].ToBoolean() ? 1 : 0;
        check(api_.setProperty(handle_, "sub-visibility", MPV_FORMAT_FLAG, &visible), "set subtitle visibility");
        return info.Env().Undefined();
    }

    Napi::Value SetSubtitlePosition(const Napi::CallbackInfo &info)
    {
        double position = info.Length() > 0 ? info[0].ToNumber().DoubleValue() : 100.0;
        if (position < 0.0)
            position = 0.0;
        if (position > 100.0)
            position = 100.0;
        check(api_.setProperty(handle_, "sub-pos", MPV_FORMAT_DOUBLE, &position), "set subtitle position");
        return info.Env().Undefined();
    }

    Napi::Value SetSubtitleScale(const Napi::CallbackInfo &info)
    {
        double scale = info.Length() > 0 ? info[0].ToNumber().DoubleValue() : 1.0;
        if (scale < 0.5)
            scale = 0.5;
        if (scale > 2.0)
            scale = 2.0;
        check(api_.setProperty(handle_, "sub-scale", MPV_FORMAT_DOUBLE, &scale), "set subtitle scale");
        return info.Env().Undefined();
    }

    std::string getPropertyString(const std::string &name)
    {
        char *value = api_.getPropertyString(handle_, name.c_str());
        if (!value)
            return {};
        std::string out(value);
        api_.freeData(value);
        return out;
    }

    Napi::Value AudioTracks(const Napi::CallbackInfo &info)
    {
        Napi::Array tracks = Napi::Array::New(info.Env());
        int64_t count = 0;
        if (api_.getProperty(handle_, "track-list/count", MPV_FORMAT_INT64, &count) < 0)
            return tracks;
        uint32_t outIndex = 0;
        for (int64_t index = 0; index < count; ++index) {
            const std::string prefix = "track-list/" + std::to_string(index) + "/";
            if (getPropertyString(prefix + "type") != "audio")
                continue;
            int64_t id = 0;
            if (api_.getProperty(handle_, (prefix + "id").c_str(), MPV_FORMAT_INT64, &id) < 0)
                continue;
            const std::string title = getPropertyString(prefix + "title");
            const std::string language = getPropertyString(prefix + "lang");
            const std::string codec = getPropertyString(prefix + "codec");
            int selected = 0;
            api_.getProperty(handle_, (prefix + "selected").c_str(), MPV_FORMAT_FLAG, &selected);
            Napi::Object track = Napi::Object::New(info.Env());
            track.Set("id", Napi::Number::New(info.Env(), static_cast<double>(id)));
            track.Set("label", title.empty() ? (!language.empty() ? language : (!codec.empty() ? codec : "Audio " + std::to_string(id))) : title);
            track.Set("language", language);
            track.Set("codec", codec);
            track.Set("selected", Napi::Boolean::New(info.Env(), selected != 0));
            tracks.Set(outIndex++, track);
        }
        return tracks;
    }

    Napi::Value SetAudioTrack(const Napi::CallbackInfo &info)
    {
        int64_t trackId = info.Length() > 0 ? info[0].ToNumber().Int64Value() : 0;
        if (trackId <= 0)
            throw Napi::RangeError::New(info.Env(), "audio track id must be positive");
        check(api_.setProperty(handle_, "aid", MPV_FORMAT_INT64, &trackId), "set audio track");
        return info.Env().Undefined();
    }

    Napi::Value SetAudioDelay(const Napi::CallbackInfo &info)
    {
        double delay = info.Length() > 0 ? info[0].ToNumber().DoubleValue() : 0.0;
        if (delay < -30.0)
            delay = -30.0;
        if (delay > 30.0)
            delay = 30.0;
        check(api_.setProperty(handle_, "audio-delay", MPV_FORMAT_DOUBLE, &delay), "set audio delay");
        return info.Env().Undefined();
    }

    Napi::Value SetHardwareAcceleration(const Napi::CallbackInfo &info)
    {
        const bool enabled = info.Length() == 0 || info[0].ToBoolean();
        const char *value = enabled ? "auto-safe" : "no";
        const char *args[] = { "set", "hwdec", value, nullptr };
        check(api_.command(handle_, args), "set hardware acceleration");
        return info.Env().Undefined();
    }

    Napi::Value CreateSoftwareRenderer(const Napi::CallbackInfo &info)
    {
        if (renderContext_)
            return rendererInfo(info.Env());
        int width = info.Length() > 0 ? info[0].ToNumber().Int32Value() : 640;
        int height = info.Length() > 1 ? info[1].ToNumber().Int32Value() : 360;
        bool useSharedBuffer = false;
        if (info.Length() > 2) {
            if (info[2].IsBoolean()) {
                useSharedBuffer = info[2].As<Napi::Boolean>().Value();
            } else if (info[2].IsObject()) {
                Napi::Object options = info[2].As<Napi::Object>();
                Napi::Value shared = options.Get("shared");
                useSharedBuffer = !shared.IsEmpty() && shared.ToBoolean().Value();
                Napi::Value buffer = options.Get("buffer");
                if (!buffer.IsEmpty() && buffer.IsSharedArrayBuffer()) {
                    providedSharedFrame_ = Napi::Persistent(buffer.As<Napi::SharedArrayBuffer>());
                }
            }
        }
        if (width <= 0 || height <= 0)
            throw Napi::RangeError::New(info.Env(), "renderer size must be positive");

        setOption("vo", "libmpv");
        const char *apiType = MPV_RENDER_API_TYPE_SW;
        mpv_render_param params[] = {
            { MPV_RENDER_PARAM_API_TYPE, const_cast<char *>(apiType) },
            { MPV_RENDER_PARAM_INVALID, nullptr }
        };
        mpv_render_context *context = nullptr;
        check(api_.renderContextCreate(&context, handle_, params), "create mpv software render context");
        renderContext_ = context;
        renderWidth_ = width;
        renderHeight_ = height;
        frameByteLength_ = static_cast<size_t>(width) * static_cast<size_t>(height) * 4;
        frameSequence_ = 0;
        if (useSharedBuffer) {
            if (!providedSharedFrame_.IsEmpty()) {
                Napi::SharedArrayBuffer buffer = providedSharedFrame_.Value();
                if (buffer.ByteLength() < frameByteLength_) {
                    providedSharedFrame_.Reset();
                    throw Napi::RangeError::New(info.Env(), "shared frame buffer is too small");
                }
                framePointer_ = static_cast<uint8_t *>(buffer.Data());
            } else {
                Napi::SharedArrayBuffer buffer = Napi::SharedArrayBuffer::New(info.Env(), frameByteLength_);
                providedSharedFrame_ = Napi::Persistent(buffer);
                framePointer_ = static_cast<uint8_t *>(buffer.Data());
            }
            frameShared_ = true;
        } else {
            frame_.assign(frameByteLength_, 0);
            framePointer_ = frame_.data();
            frameShared_ = false;
        }
        api_.renderContextSetUpdateCallback(renderContext_, &NativeMpvController::onRenderUpdate, this);
        return rendererInfo(info.Env());
    }

    Napi::Value RenderFrame(const Napi::CallbackInfo &info)
    {
        if (!renderContext_)
            throw Napi::Error::New(info.Env(), "renderer is not initialized");
        api_.renderContextUpdate(renderContext_);
        int size[2] = { renderWidth_, renderHeight_ };
        const char *format = "rgb0";
        size_t stride = static_cast<size_t>(renderWidth_) * 4;
        int blockForTargetTime = 0;
        mpv_render_param params[] = {
            { MPV_RENDER_PARAM_SW_SIZE, size },
            { MPV_RENDER_PARAM_SW_FORMAT, const_cast<char *>(format) },
            { MPV_RENDER_PARAM_SW_STRIDE, &stride },
            { MPV_RENDER_PARAM_SW_POINTER, framePointer_ },
            { MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, &blockForTargetTime },
            { MPV_RENDER_PARAM_INVALID, nullptr }
        };
        check(api_.renderContextRender(renderContext_, params), "render mpv frame");
        frameSequence_ += 1;
        if (frameShared_) {
            Napi::Object out = Napi::Object::New(info.Env());
            out.Set("shared", true);
            out.Set("frameSequence", static_cast<double>(frameSequence_));
            out.Set("byteLength", static_cast<double>(frameByteLength_));
            return out;
        }
        return Napi::Buffer<uint8_t>::Copy(info.Env(), frame_.data(), frame_.size());
    }

    Napi::Value DestroyRenderer(const Napi::CallbackInfo &info)
    {
        destroyRenderer();
        return info.Env().Undefined();
    }

    Napi::Value Dispose(const Napi::CallbackInfo &info)
    {
        dispose();
        return info.Env().Undefined();
    }

    void dispose()
    {
        if (disposed_)
            return;
        disposed_ = true;
        destroyRenderer();
        running_ = false;
        if (eventThread_.joinable())
            eventThread_.join();
        if (handle_) {
            api_.terminateDestroy(handle_);
            handle_ = nullptr;
        }
        available_ = false;
        if (eventCallback_)
            eventCallback_.Release();
#ifdef _WIN32
        if (api_.library) {
            FreeLibrary(api_.library);
            api_.library = nullptr;
        }
#endif
    }

    void destroyRenderer()
    {
        if (!renderContext_)
            return;
        api_.renderContextSetUpdateCallback(renderContext_, nullptr, nullptr);
        api_.renderContextFree(renderContext_);
        renderContext_ = nullptr;
        frame_.clear();
        providedSharedFrame_.Reset();
        framePointer_ = nullptr;
        frameByteLength_ = 0;
        frameSequence_ = 0;
        frameShared_ = false;
        renderWidth_ = 0;
        renderHeight_ = 0;
    }

    Napi::Object rendererInfo(Napi::Env env) const
    {
        Napi::Object out = Napi::Object::New(env);
        out.Set("width", renderWidth_);
        out.Set("height", renderHeight_);
        out.Set("format", "rgb0");
        out.Set("byteLength", static_cast<double>(frameByteLength_));
        if (frameShared_) {
            out.Set("shared", true);
            out.Set("buffer", providedSharedFrame_.Value());
        }
        return out;
    }

    MpvApi api_;
    mpv_handle *handle_ = nullptr;
    mpv_render_context *renderContext_ = nullptr;
    Napi::ThreadSafeFunction eventCallback_;
    std::thread eventThread_;
    std::atomic<bool> running_ { false };
    bool disposed_ = false;
    bool available_ = false;
    double position_ = 0.0;
    double duration_ = 0.0;
    bool paused_ = false;
    int volume_ = 100;
    double speed_ = 1.0;
    std::mutex stateMutex_;
    int renderWidth_ = 0;
    int renderHeight_ = 0;
    std::vector<uint8_t> frame_;
    Napi::Reference<Napi::SharedArrayBuffer> providedSharedFrame_;
    uint8_t *framePointer_ = nullptr;
    size_t frameByteLength_ = 0;
    uint64_t frameSequence_ = 0;
    bool frameShared_ = false;
};

Napi::Object InitAll(Napi::Env env, Napi::Object exports)
{
    return NativeMpvController::Init(env, exports);
}

} // namespace

NODE_API_MODULE(mpv_addon, InitAll)
