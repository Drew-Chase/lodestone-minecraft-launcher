// The activity agent the launcher passes to a game with `-javaagent`. It records the files, addresses, processes and
// native libraries each mod touches, for the Mods tab's access log. One jar runs on every Java the game uses (8 to 25),
// so the main code is compiled for Java 8. ASM is shaded under the agent's own package, so it never meets the ASM that
// Fabric, Forge and Mixin put on the class path.

plugins {
    java
    id("com.gradleup.shadow") version "9.0.0"
}

group = "com.lodestonelauncher"
version = "1"

repositories {
    mavenCentral()
}

val asmVersion = "9.10.1"

val testmod: SourceSet by sourceSets.creating

dependencies {
    implementation("org.ow2.asm:asm:$asmVersion")
    testImplementation(platform("org.junit:junit-bom:5.11.4"))
    testImplementation("org.junit.jupiter:junit-jupiter")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
}

tasks.compileJava {
    options.release.set(8)
    options.encoding = "UTF-8"
    // Java 21 and newer warn that release 8 is old; the agent targets it on purpose.
    options.compilerArgs.add("-Xlint:-options")
}

tasks.named<JavaCompile>("compileTestmodJava") {
    options.release.set(8)
    options.compilerArgs.add("-Xlint:-options")
}

tasks.compileTestJava {
    options.release.set(17)
}

// The stand-in mod the end-to-end test runs under the agent, from its own folder of "mods".
val testmodJar by tasks.registering(Jar::class) {
    archiveFileName.set("testmod.jar")
    destinationDirectory.set(layout.buildDirectory.dir("e2e/instance/mods"))
    from(testmod.output)
}

tasks.jar {
    enabled = false
}

tasks.shadowJar {
    archiveFileName.set("lodestone-agent.jar")
    archiveClassifier.set("")
    relocate("org.objectweb.asm", "com.lodestonelauncher.agent.shaded.asm")
    minimize()
    // The same sources give the same bytes, so the launcher's content-addressed copy only changes with the code.
    isPreserveFileTimestamps = false
    isReproducibleFileOrder = true
    exclude("module-info.class", "META-INF/versions/**", "META-INF/maven/**", "META-INF/*.SF", "META-INF/*.RSA")
    manifest {
        attributes(
            "Premain-Class" to "com.lodestonelauncher.agent.Agent",
            "Agent-Class" to "com.lodestonelauncher.agent.Agent",
            "Can-Retransform-Classes" to "true",
            "Can-Redefine-Classes" to "true",
            "Implementation-Title" to "Lodestone activity agent",
            "Implementation-Version" to project.version,
        )
    }
}

tasks.assemble {
    dependsOn(tasks.shadowJar)
}

tasks.test {
    useJUnitPlatform()
    dependsOn(tasks.shadowJar, testmodJar)
    systemProperty("agent.jar", tasks.shadowJar.get().archiveFile.get().asFile.absolutePath)
    systemProperty("testmod.jar", testmodJar.get().archiveFile.get().asFile.absolutePath)
    systemProperty("e2e.dir", layout.buildDirectory.dir("e2e").get().asFile.absolutePath)
    // `-Pe2eJava=/path/to/bin/java` runs the end-to-end test on another Java, such as 8 or 25.
    providers.gradleProperty("e2eJava").orNull?.let { systemProperty("e2e.java", it) }
}
