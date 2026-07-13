{
  "targets": [
    {
      "target_name": "mpv-addon",
      "sources": [ "mpv_controller.cpp" ],
      "include_dirs": [
        "<!@(node -p \"require('node-addon-api').include\")",
        "../../../third_party/mpv/include"
      ],
      "defines": [
        "NAPI_CPP_EXCEPTIONS",
        "NAPI_EXPERIMENTAL"
      ],
      "msvs_settings": {
        "VCCLCompilerTool": {
          "ExceptionHandling": 1,
          "AdditionalOptions": [ "/EHsc", "/utf-8" ]
        }
      }
    }
  ]
}
