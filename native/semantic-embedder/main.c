// LiteRT-LM v0.20.0 C API. The helper owns all runtime state so a fault in
// the accelerator does not take down the reader.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

typedef struct LiteRtLmEmbeddingEngineSettings Settings;
typedef struct LiteRtLmEmbeddingEngine Engine;
typedef struct LiteRtLmEmbeddingOptions Options;
typedef struct LiteRtLmEmbeddingResponse Response;
typedef struct LiteRtLmInputData Input;

extern int litert_lm_embedding_engine_settings_create(const char *, const char *,
    const char *, const char *, Settings **);
extern void litert_lm_embedding_engine_settings_delete(Settings *);
extern int litert_lm_embedding_engine_settings_set_cache_dir(Settings *, const char *);
extern int litert_lm_embedding_engine_create(const Settings *, Engine **);
extern void litert_lm_embedding_engine_delete(Engine *);
extern int litert_lm_embedding_options_create(Options **);
extern void litert_lm_embedding_options_delete(Options *);
extern int litert_lm_embedding_options_set_input_overflow_strategy(Options *, int);
extern int litert_lm_input_data_create(int, const void *, size_t, Input **);
extern void litert_lm_input_data_delete(Input *);
extern int litert_lm_embedding_engine_compute_embedding(Engine *, const Input *const *,
    size_t, const Options *, Response **);
extern int litert_lm_embedding_response_get_size(const Response *, size_t *);
extern int litert_lm_embedding_response_get_values(const Response *, const float **);
extern void litert_lm_embedding_response_delete(Response *);

enum { DIMENSIONS = 768, MAX_INPUT_BYTES = 16384 };

static Engine *open_engine(const char *model, const char *cache, const char *backend) {
    Settings *settings = NULL;
    Engine *engine = NULL;
    if (litert_lm_embedding_engine_settings_create(model, backend, NULL, NULL, &settings) != 0)
        return NULL;
    if (litert_lm_embedding_engine_settings_set_cache_dir(settings, cache) == 0)
        litert_lm_embedding_engine_create(settings, &engine);
    litert_lm_embedding_engine_settings_delete(settings);
    return engine;
}

// The app and this arm64 helper use little-endian frames. Each request is a
// byte count followed by UTF-8. Responses begin with one byte (1 = vector).
int main(int argc, char **argv) {
    if (argc != 3)
        return 2;
    Engine *engine = open_engine(argv[1], argv[2], "gpu");
    if (!engine)
        engine = open_engine(argv[1], argv[2], "cpu");
    if (!engine)
        return 3;
    Options *options = NULL;
    if (litert_lm_embedding_options_create(&options) != 0 ||
        litert_lm_embedding_options_set_input_overflow_strategy(options, 1) != 0) {
        if (options)
            litert_lm_embedding_options_delete(options);
        litert_lm_embedding_engine_delete(engine);
        return 3;
    }
    uint32_t count = 0;
    unsigned char buffer[MAX_INPUT_BYTES];
    while (fread(&count, sizeof(count), 1, stdin) == 1) {
        if (count == 0 || count > sizeof(buffer) || fread(buffer, 1, count, stdin) != count)
            break;
        Input *input = NULL;
        Response *response = NULL;
        size_t size = 0;
        const float *values = NULL;
        int ok = litert_lm_input_data_create(0, buffer, count, &input) == 0;
        if (ok) {
            const Input *inputs[] = {input};
            ok = litert_lm_embedding_engine_compute_embedding(engine, inputs, 1, options, &response) == 0
                && litert_lm_embedding_response_get_size(response, &size) == 0
                && size == DIMENSIONS
                && litert_lm_embedding_response_get_values(response, &values) == 0
                && values != NULL;
        }
        int wrote = fputc(ok, stdout) != EOF
            && (!ok || fwrite(values, sizeof(float), size, stdout) == size)
            && fflush(stdout) == 0;
        if (response)
            litert_lm_embedding_response_delete(response);
        if (input)
            litert_lm_input_data_delete(input);
        if (!wrote)
            break;
    }
    litert_lm_embedding_options_delete(options);
    litert_lm_embedding_engine_delete(engine);
    return 0;
}
