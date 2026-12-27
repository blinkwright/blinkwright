# Yours to change. ST's own example is the first version.
set(settings "${CMAKE_CURRENT_SOURCE_DIR}/src/stm32@LOWER@xx_hal_conf.h")
if(NOT EXISTS "${settings}")
  file(READ "${hal}/Inc/stm32@LOWER@xx_hal_conf_template.h" text)
  # What this chip lacks, or what these drivers cannot compile for it.
  foreach(module @MISSING@)
    string(REPLACE "#define HAL_${module}_MODULE_ENABLED"
      "/* #define HAL_${module}_MODULE_ENABLED */" text "${text}")
  endforeach()
  file(WRITE "${settings}" "${text}")
endif()
@SUPPLY_NOTE@target_compile_definitions(firmware PRIVATE USE_HAL_DRIVER @DEVICE@@CORE_NAME@@SUPPLY@)
target_include_directories(firmware PRIVATE src "${hal}/Inc" "${cmsis}/Include" "${device}/Include")
# All drivers. The linker leaves out what the program does not use.
file(GLOB drivers "${hal}/Src/*.c")
list(FILTER drivers EXCLUDE REGEX "_template[.]c$")
list(APPEND drivers
  "${device}/Source/Templates/system_stm32@LOWER@xx.c"
  "${device}/Source/Templates/gcc/@STARTUP@")
# Warnings in files of ST are not yours to correct. In older versions, compilers of
# today refuse what they only warned about at that time.
set_source_files_properties(${drivers} PROPERTIES COMPILE_OPTIONS
  "-w;-Wno-error=implicit-function-declaration;-Wno-error=int-conversion;-Wno-error=incompatible-pointer-types")
target_sources(firmware PRIVATE ${drivers})
