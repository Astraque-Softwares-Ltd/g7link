// SPDX-License-Identifier: GPL-3.0-or-later
// The hardware encoder of a screen, and which of this PC's devices it runs on. For
// linux_video_codec.cpp only.
#pragma once

#include "linux_video_ffmpeg.h"

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstring>
#include <memory>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace {

// How an encoder sets its rate. VAAPI is told which; the others choose from the rate and peak.
enum class RateMode { Driver, Variable, Constant, ConstantQuality };

const char* rate_mode_name(RateMode mode)
{
    switch (mode) {
    case RateMode::Variable: return "VBR";
    case RateMode::Constant: return "CBR";
    case RateMode::ConstantQuality: return "CQP";
    case RateMode::Driver: break;
    }
    return "auto";
}

// A screen's quantizer within these: sharper costs bits a link can't carry, blurrier loses text.
constexpr int MIN_QP = 18;
constexpr int MAX_QP = 38;
// A keyframe at the start and when asked for; the caller asks for one at least this often.
constexpr int KEYFRAME_EVERY_SECONDS = 30;
// VAAPI can't change its rate in place; a new encoder at the new rate, at most this often.
constexpr auto REBUILD_EVERY = std::chrono::seconds(5);

// The quantizer a constant-quality encoder (a driver offering nothing else, such as Intel's
// low-power H.264 on Gen9 without HuC) gets for `bitrate`: 24 at a tenth of a bit per pixel,
// six steps for each doubling or halving of the rate.
int quantizer_for(int width, int height, int fps, int bitrate)
{
    const double pixels = static_cast<double>(width) * height * std::max(fps, 1);
    const double bits_per_pixel = pixels > 0 ? bitrate / pixels : 0.1;
    const double qp = 24.0 - 6.0 * std::log2(std::max(bits_per_pixel, 1e-6) / 0.1);
    return std::clamp(static_cast<int>(std::lround(qp)), MIN_QP, MAX_QP);
}

struct EncoderCandidate
{
    const AVCodec* codec;
    std::string device;
    bool low_power;
    RateMode mode;
};

struct Encoder
{
    const Api& functions = api();
    AVCodecContext* context = nullptr;
    AVBufferRef* device = nullptr;
    AVFrame* software = nullptr;
    AVFrame* hardware = nullptr;
    AVPacket* packet = nullptr;
    AVHWDeviceType device_type = AV_HWDEVICE_TYPE_NONE;
    bool keyframe_requested = true;
    // The quantizer of a constant-quality encoder; 0 for one that sets a rate.
    int quantizer = 0;
    // What the stats line calls it: the FFmpeg encoder, and how it sets its rate.
    std::string label;
    std::chrono::steady_clock::time_point built = std::chrono::steady_clock::now();

    ~Encoder()
    {
        functions.packet_free(&packet);
        functions.frame_free(&hardware);
        functions.frame_free(&software);
        functions.free_context(&context);
        functions.buffer_unref(&device);
    }

    void configure_options()
    {
        functions.set_optional_option(context->priv_data, "async_depth", "1");
        if (device_type == AV_HWDEVICE_TYPE_CUDA) {
            functions.set_optional_option(context->priv_data, "forced-idr", "1");
            functions.set_optional_option(context->priv_data, "preset", "p1");
            functions.set_optional_option(context->priv_data, "tune", "ull");
            functions.set_optional_option(context->priv_data, "zerolatency", "1");
            functions.set_optional_option(context->priv_data, "delay", "0");
            functions.set_optional_option(context->priv_data, "rc-lookahead", "0");
        } else if (device_type == AV_HWDEVICE_TYPE_QSV) {
            functions.set_optional_option(context->priv_data, "preset", "veryfast");
            functions.set_optional_option(context->priv_data, "forced_idr", "1");
            functions.set_optional_option(context->priv_data, "look_ahead", "0");
            functions.set_optional_option(context->priv_data, "look_ahead_depth", "0");
        }
    }

    // The rate fields for `bitrate`: a variable rate peaks at one and a half times it.
    void set_rate(int bitrate, RateMode mode)
    {
        context->bit_rate = bitrate;
        context->rc_max_rate = mode == RateMode::Constant ? bitrate : bitrate / 2 * 3;
        context->rc_buffer_size = bitrate / 2;
    }

    void initialize(const EncoderCandidate& candidate, int width, int height, int fps, int bitrate)
    {
        const AVCodec* codec = candidate.codec;
        const AVCodecHWConfig* configuration = nullptr;
        for (int i = 0; (configuration = functions.hw_config(codec, i)); ++i) {
            if (configuration->device_type == AV_HWDEVICE_TYPE_QSV) {
                // FFmpeg handles QSV's surface alignment when supplied NV12 and a hardware device.
                if (configuration->pix_fmt == AV_PIX_FMT_NV12
                    && (configuration->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX)) break;
            } else if (configuration->methods & AV_CODEC_HW_CONFIG_METHOD_HW_FRAMES_CTX) {
                break;
            }
        }
        if (!configuration) throw std::runtime_error("No hardware encoder configuration");
        device_type = configuration->device_type;
        create_device(functions, device_type, candidate.device, &device);
        context = functions.alloc_context(codec);
        if (!context) throw std::bad_alloc();
        context->width = width;
        context->height = height;
        context->time_base = AVRational{1, 1000000};
        context->framerate = AVRational{fps, 1};
        context->sample_aspect_ratio = AVRational{1, 1};
        context->pix_fmt = configuration->pix_fmt;
        set_rate(bitrate, candidate.mode);
        context->qmin = MIN_QP;
        context->qmax = MAX_QP;
        context->gop_size = fps * KEYFRAME_EVERY_SECONDS;
        context->max_b_frames = 0;
        context->flags |= AV_CODEC_FLAG_LOW_DELAY;
        // High: CABAC and 8x8 transforms, which keep text sharp for fewer bits.
#if LIBAVCODEC_VERSION_MAJOR >= 61
        context->profile = codec->id == AV_CODEC_ID_HEVC ? AV_PROFILE_HEVC_MAIN : AV_PROFILE_H264_HIGH;
#else
        context->profile = codec->id == AV_CODEC_ID_HEVC ? FF_PROFILE_HEVC_MAIN : FF_PROFILE_H264_HIGH;
#endif
        context->color_range = AVCOL_RANGE_MPEG;
        context->colorspace = AVCOL_SPC_BT709;
        context->color_primaries = AVCOL_PRI_BT709;
        context->color_trc = AVCOL_TRC_BT709;

        if (device_type == AV_HWDEVICE_TYPE_QSV) {
            context->hw_device_ctx = functions.buffer_ref(device);
            if (!context->hw_device_ctx) throw std::bad_alloc();
        } else {
            context->hw_frames_ctx = functions.frames_alloc(device);
            if (!context->hw_frames_ctx) throw std::bad_alloc();
            auto* frames = reinterpret_cast<AVHWFramesContext*>(context->hw_frames_ctx->data);
            frames->format = context->pix_fmt;
            frames->sw_format = AV_PIX_FMT_NV12;
            frames->width = width;
            frames->height = height;
            // VAAPI uses a fixed pool; reserve space for reference and in-flight frames.
            frames->initial_pool_size = device_type == AV_HWDEVICE_TYPE_VAAPI ? 20 : 4;
            functions.check(functions.frames_init(context->hw_frames_ctx), "Create hardware frame pool");
        }

        configure_options();
        label = codec->name;
        if (device_type == AV_HWDEVICE_TYPE_VAAPI) {
            functions.set_optional_option(context->priv_data, "low_power", candidate.low_power ? "1" : "0");
            if (candidate.mode != RateMode::Driver)
                functions.set_optional_option(context->priv_data, "rc_mode", rate_mode_name(candidate.mode));
            if (candidate.mode == RateMode::ConstantQuality) {
                quantizer = quantizer_for(width, height, fps, bitrate);
                functions.set_optional_option(context->priv_data, "qp", std::to_string(quantizer).c_str());
            }
            if (candidate.low_power) label += " low-power";
            label += std::string(" ") + rate_mode_name(candidate.mode);
            if (quantizer) label += " " + std::to_string(quantizer);
        }
        functions.check(functions.open(context, codec, nullptr), "Open video encoder");

        software = functions.frame_alloc();
        hardware = functions.frame_alloc();
        packet = functions.packet_alloc();
        if (!software || !hardware || !packet) throw std::bad_alloc();
        software->format = AV_PIX_FMT_NV12;
        software->width = width;
        software->height = height;
        functions.check(functions.frame_buffer(software, 32), "Allocate NV12 frame");
    }

    void send(const uint8_t* bytes, size_t length, int64_t time_us)
    {
        const size_t width = context->width;
        const size_t height = context->height;
        if (length != width * height * 3 / 2) throw std::runtime_error("Invalid NV12 frame length");
        functions.check(functions.frame_writable(software), "Make NV12 frame writable");
        for (size_t y = 0; y < height; ++y)
            std::memcpy(software->data[0] + y * software->linesize[0], bytes + y * width, width);
        for (size_t y = 0; y < height / 2; ++y)
            std::memcpy(software->data[1] + y * software->linesize[1], bytes + width * height + y * width, width);
        AVFrame* input = software;
        if (context->hw_frames_ctx) {
            functions.frame_unref(hardware);
            functions.check(functions.hardware_buffer(context->hw_frames_ctx, hardware, 0), "Allocate GPU frame");
            functions.check(functions.transfer(hardware, software, 0), "Upload NV12 frame");
            input = hardware;
        }
        input->pts = time_us;
        input->pict_type = keyframe_requested ? AV_PICTURE_TYPE_I : AV_PICTURE_TYPE_NONE;
        functions.check(functions.send(context, input), "Encode video frame");
        keyframe_requested = false;
    }
};

struct EncoderBackend
{
    AVHWDeviceType device_type;
    const char* h264;
    const char* hevc;
};

constexpr std::array<EncoderBackend, 3> encoder_backends = {{
    {AV_HWDEVICE_TYPE_CUDA, "h264_nvenc", "hevc_nvenc"},
    {AV_HWDEVICE_TYPE_VAAPI, "h264_vaapi", "hevc_vaapi"},
    {AV_HWDEVICE_TYPE_QSV, "h264_qsv", "hevc_qsv"},
}};

struct EncoderSelection
{
    const Api& functions = api();
    int width;
    int height;
    int fps;
    int bitrate;
    std::vector<EncoderCandidate> candidates;
    size_t next_candidate = 0;
    std::unique_ptr<Encoder> current;

    EncoderSelection(bool hevc, int width, int height, int fps, int bitrate)
        : width(width), height(height), fps(fps), bitrate(bitrate)
    {
        // A rate the driver keeps to first, on each device; VAAPI is told which. A
        // constant quantizer last, for drivers that offer nothing else.
        std::vector<EncoderCandidate> constant_quality;
        for (const auto& backend : encoder_backends) {
            const AVCodec* codec = functions.find_encoder(hevc ? backend.hevc : backend.h264);
            if (!codec) continue;
            const auto devices = video_devices(backend.device_type);
            if (backend.device_type != AV_HWDEVICE_TYPE_VAAPI) {
                for (const auto& device : devices) candidates.push_back({codec, device, false, RateMode::Driver});
                continue;
            }
            for (const auto mode : {RateMode::Variable, RateMode::Constant}) {
                for (const auto& device : devices) {
                    candidates.push_back({codec, device, false, mode});
                    candidates.push_back({codec, device, true, mode});
                }
            }
            for (const auto& device : devices) {
                constant_quality.push_back({codec, device, true, RateMode::ConstantQuality});
                constant_quality.push_back({codec, device, false, RateMode::ConstantQuality});
            }
        }
        candidates.insert(candidates.end(), constant_quality.begin(), constant_quality.end());
        select_next();
    }

    static std::string describe(const EncoderCandidate& candidate)
    {
        std::string name = std::string(candidate.codec->name) + "[" + candidate.device;
        if (candidate.mode != RateMode::Driver) {
            if (candidate.low_power) name += " low-power";
            name += std::string(" ") + rate_mode_name(candidate.mode);
        }
        return name + "]";
    }

    void select_next()
    {
        current.reset();
        std::string failures;
        while (next_candidate < candidates.size()) {
            const auto& candidate = candidates[next_candidate++];
            try {
                auto encoder = std::make_unique<Encoder>();
                encoder->initialize(candidate, width, height, fps, bitrate);
                current = std::move(encoder);
                return;
            } catch (const std::exception& failure) {
                failures += describe(candidate) + ": " + failure.what() + "; ";
            }
        }
        throw std::runtime_error(failures.empty() ? "No hardware encoder is available" : failures);
    }

    // VAAPI's rate is fixed once it opens: the same encoder again at `rate`, which starts
    // with a keyframe. Not within REBUILD_EVERY of the last; a constant quantizer only
    // when the rate moves it.
    bool rebuild(int rate)
    {
        if (!current || next_candidate == 0) return false;
        const auto& candidate = candidates[next_candidate - 1];
        if (candidate.mode == RateMode::ConstantQuality
            && quantizer_for(width, height, fps, rate) == current->quantizer) {
            bitrate = rate;
            return true;
        }
        if (std::chrono::steady_clock::now() - current->built < REBUILD_EVERY) return false;
        auto encoder = std::make_unique<Encoder>();
        encoder->initialize(candidate, width, height, fps, rate);
        current = std::move(encoder);
        bitrate = rate;
        return true;
    }

    Encoder& active()
    {
        if (!current) throw std::runtime_error("Hardware encoding devices exhausted");
        return *current;
    }
};

} // namespace
